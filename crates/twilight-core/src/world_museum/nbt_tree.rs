//! A small, bounded NBT tree reader for chunk data.
//!
//! `level.dat` gets its own reader that only keeps the fields the museum shows.
//! A chunk needs its sections and palettes instead, so this one builds a tree —
//! but every length and every level of nesting is capped, and a malformed file
//! is an error rather than a partial guess.

use anyhow::{bail, ensure, Context, Result};

const MAX_DEPTH: u32 = 48;
const MAX_STRING_BYTES: usize = 64 * 1024;
const MAX_COLLECTION: usize = 1 << 20;
const MAX_BYTES_ARRAY: usize = 1 << 20;

/// One tag, kept as what it holds.
#[derive(Debug, PartialEq)]
pub(super) enum Nbt {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
    List(Vec<Nbt>),
    Compound(Vec<(String, Nbt)>),
    ByteArray(Vec<u8>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Nbt {
    pub(super) fn get(&self, key: &str) -> Option<&Nbt> {
        match self {
            Nbt::Compound(entries) => entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    pub(super) fn as_list(&self) -> Option<&[Nbt]> {
        match self {
            Nbt::List(items) => Some(items),
            _ => None,
        }
    }

    pub(super) fn as_str(&self) -> Option<&str> {
        match self {
            Nbt::String(value) => Some(value),
            _ => None,
        }
    }

    pub(super) fn as_byte(&self) -> Option<i8> {
        match self {
            Nbt::Byte(value) => Some(*value),
            _ => None,
        }
    }

    pub(super) fn as_int(&self) -> Option<i32> {
        match self {
            Nbt::Int(value) => Some(*value),
            _ => None,
        }
    }

    /// The entries of a compound, for structures stored as a compound keyed by
    /// name rather than as a list.
    pub(super) fn entries(&self) -> Option<&[(String, Nbt)]> {
        match self {
            Nbt::Compound(items) => Some(items),
            _ => None,
        }
    }

    pub(super) fn as_longs(&self) -> Option<&[i64]> {
        match self {
            Nbt::LongArray(values) => Some(values),
            _ => None,
        }
    }
}

/// Read the root compound of one uncompressed chunk payload.
pub(super) fn parse(bytes: &[u8]) -> Result<Nbt> {
    let mut reader = Reader { bytes, at: 0 };
    let tag = reader.u8()?;
    ensure!(tag == 10, "the chunk root is not a compound");
    let _name = reader.string()?;
    let root = reader.payload(tag, 0)?;
    Ok(root)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn u8(&mut self) -> Result<u8> {
        let byte = *self
            .bytes
            .get(self.at)
            .context("the chunk ended in the middle of a tag")?;
        self.at += 1;
        Ok(byte)
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .at
            .checked_add(len)
            .context("the chunk is longer than it claims")?;
        ensure!(end <= self.bytes.len(), "the chunk ended early");
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn i8(&mut self) -> Result<i8> {
        Ok(self.u8()? as i8)
    }

    fn i16(&mut self) -> Result<i16> {
        Ok(i16::from_be_bytes(self.take(2)?.try_into()?))
    }

    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into()?))
    }

    fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_be_bytes(self.take(8)?.try_into()?))
    }

    fn string(&mut self) -> Result<String> {
        // NBT stores a string length as an unsigned short, so 32,768 bytes and up
        // are valid strings rather than negative ones.
        let len = usize::from(u16::from_be_bytes(self.take(2)?.try_into()?));
        ensure!(len <= MAX_STRING_BYTES, "the chunk stores an oversized string");
        Ok(String::from_utf8_lossy(self.take(len)?).into_owned())
    }

    fn count(&mut self, label: &str) -> Result<usize> {
        let len = self.i32()?;
        ensure!(len >= 0, "the chunk stores a negative {label} length");
        let len = len as usize;
        ensure!(len <= MAX_COLLECTION, "the chunk stores an oversized {label}");
        Ok(len)
    }

    fn payload(&mut self, tag: u8, depth: u32) -> Result<Nbt> {
        ensure!(depth <= MAX_DEPTH, "the chunk nests too deeply");
        Ok(match tag {
            1 => Nbt::Byte(self.i8()?),
            2 => Nbt::Short(self.i16()?),
            3 => Nbt::Int(self.i32()?),
            4 => Nbt::Long(self.i64()?),
            5 => Nbt::Float(f32::from_be_bytes(self.take(4)?.try_into()?)),
            6 => Nbt::Double(f64::from_be_bytes(self.take(8)?.try_into()?)),
            7 => {
                let len = self.count("byte array")?;
                ensure!(len <= MAX_BYTES_ARRAY, "the chunk stores an oversized byte array");
                Nbt::ByteArray(self.take(len)?.to_vec())
            }
            8 => Nbt::String(self.string()?),
            9 => {
                let inner = self.u8()?;
                let len = self.count("list")?;
                let mut items = Vec::new();
                for _ in 0..len {
                    items.push(self.payload(inner, depth + 1)?);
                }
                Nbt::List(items)
            }
            10 => {
                let mut entries = Vec::new();
                loop {
                    let inner = self.u8()?;
                    if inner == 0 {
                        break;
                    }
                    ensure!(inner <= 12, "the chunk uses an unknown tag ({inner})");
                    let name = self.string()?;
                    entries.push((name, self.payload(inner, depth + 1)?));
                    ensure!(
                        entries.len() <= MAX_COLLECTION,
                        "the chunk stores a compound of more than {MAX_COLLECTION} entries"
                    );
                }
                Nbt::Compound(entries)
            }
            11 => {
                let len = self.count("int array")?;
                let mut values = Vec::new();
                for _ in 0..len {
                    values.push(self.i32()?);
                }
                Nbt::IntArray(values)
            }
            12 => {
                let len = self.count("long array")?;
                let mut values = Vec::new();
                for _ in 0..len {
                    values.push(self.i64()?);
                }
                Nbt::LongArray(values)
            }
            other => bail!("the chunk uses an unsupported tag ({other})"),
        })
    }
}
