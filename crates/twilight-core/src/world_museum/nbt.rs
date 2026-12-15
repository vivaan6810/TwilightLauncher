//! Bounded reader for the handful of `level.dat` fields the World Museum shows.
//!
//! Minecraft stores `level.dat` as a gzip-compressed NBT compound. Only a fixed
//! set of paths inside the top-level `Data` compound is recorded; every other tag
//! is read and discarded. Both the compressed input and the inflated tree are
//! capped, the recursion depth is capped, and nothing here writes to disk.

use std::io::{Cursor, Read};

use anyhow::{ensure, Context, Result};
use flate2::read::GzDecoder;

/// Largest `level.dat` accepted, and the largest tree it may inflate to.
pub const MAX_LEVEL_BYTES: usize = 8 * 1024 * 1024;
const MAX_DEPTH: u32 = 64;
const MAX_LIST_ITEMS: i32 = 1_048_576;
const MAX_STRING_BYTES: usize = 1024 * 1024;

const TAG_BYTE: u8 = 1;
const TAG_INT: u8 = 3;
const TAG_DOUBLE: u8 = 6;
const TAG_STRING: u8 = 8;
const TAG_LIST: u8 = 9;
const TAG_COMPOUND: u8 = 10;

/// The recorded fields, each present only when the file actually stores it.
#[derive(Debug, Default, PartialEq)]
pub struct LevelData {
    pub level_name: Option<String>,
    pub version_name: Option<String>,
    pub game_type: Option<i32>,
    pub hardcore: Option<bool>,
    pub spawn: Option<[i32; 3]>,
    /// Where the player was standing when the world was last saved, when the
    /// save records it. Never inferred from anything else.
    pub player: Option<[f64; 3]>,
    pub icon_base64: Option<String>,
}

/// Which compound is being read, so unrelated tags can simply be consumed.
#[derive(Clone, Copy, PartialEq)]
enum Scope {
    Root,
    Data,
    Player,
    Version,
    Skip,
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(len).context("level.dat offset overflow")?;
        ensure!(end <= self.data.len(), "level.dat ends before its data does");
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn i8(&mut self) -> Result<i8> {
        Ok(self.u8()? as i8)
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    fn i16(&mut self) -> Result<i16> {
        Ok(i16::from_be_bytes(self.array()?))
    }

    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.array()?))
    }

    fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_be_bytes(self.array()?))
    }

    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_be_bytes(self.array()?))
    }

    fn f64(&mut self) -> Result<f64> {
        Ok(f64::from_be_bytes(self.array()?))
    }

    fn string(&mut self) -> Result<String> {
        let len = self.u16()? as usize;
        ensure!(len <= MAX_STRING_BYTES, "level.dat stores an oversized string");
        Ok(decode_modified_utf8(self.take(len)?))
    }
}

/// Java's modified UTF-8: `U+0000` is stored as `C0 80`, and characters outside
/// the BMP are stored as two encoded surrogates. Decode both instead of showing
/// replacement characters for names the game itself can display.
fn decode_modified_utf8(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let first = bytes[index];
        if first < 0x80 {
            out.push(first as char);
            index += 1;
        } else if first == 0xC0 && bytes.get(index + 1) == Some(&0x80) {
            out.push('\0');
            index += 2;
        } else if (0xE0..0xF0).contains(&first) && index + 2 < bytes.len() {
            let second = bytes[index + 1];
            let third = bytes[index + 2];
            let code = ((first as u32 & 0x0F) << 12) | ((second as u32 & 0x3F) << 6) | (third as u32 & 0x3F);
            if (0xD800..=0xDBFF).contains(&code) {
                // A surrogate pair written as two 3-byte sequences.
                let next = bytes.get(index + 3..index + 6);
                let low = next
                    .filter(|next| next[0] & 0xF0 == 0xE0)
                    .map(|next| ((next[0] as u32 & 0x0F) << 12) | ((next[1] as u32 & 0x3F) << 6) | (next[2] as u32 & 0x3F));
                let combined = low
                    .filter(|low| (0xDC00..=0xDFFF).contains(low))
                    .and_then(|low| char::from_u32(0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00)));
                match combined {
                    Some(character) => { out.push(character); index += 6; }
                    None => { out.push('\u{fffd}'); index += 3; }
                }
            } else {
                out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                index += 3;
            }
        } else if (0xF0..0xF8).contains(&first) && index + 3 < bytes.len() {
            let code = ((first as u32 & 0x07) << 18)
                | ((bytes[index + 1] as u32 & 0x3F) << 12)
                | ((bytes[index + 2] as u32 & 0x3F) << 6)
                | (bytes[index + 3] as u32 & 0x3F);
            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
            index += 4;
        } else {
            out.push('\u{fffd}');
            index += 1;
        }
    }
    out
}

#[derive(Default)]
struct Builder {
    level: LevelData,
    spawn: [Option<i32>; 3],
    player: Option<[f64; 3]>,
}

impl Builder {
    fn finish(mut self) -> LevelData {
        self.level.spawn = match self.spawn {
            [Some(x), Some(y), Some(z)] => Some([x, y, z]),
            _ => None,
        };
        // A position that is not a real number is not a place in a world.
        self.level.player = self.player.filter(|pos| pos.iter().all(|axis| axis.is_finite()));
        self.level
    }
}

/// Inflate and read one `level.dat` payload.
pub fn parse_level_bytes(raw: &[u8]) -> Result<LevelData> {
    ensure!(!raw.is_empty(), "level.dat is empty");
    let mut decoder = GzDecoder::new(Cursor::new(raw));
    let mut inflated = Vec::new();
    decoder
        .by_ref()
        .take(MAX_LEVEL_BYTES as u64 + 1)
        .read_to_end(&mut inflated)
        .context("level.dat is not gzip-compressed")?;
    ensure!(
        inflated.len() <= MAX_LEVEL_BYTES,
        "level.dat expands beyond 8 MiB"
    );
    parse_uncompressed(&inflated)
}

/// Read an already-inflated NBT tree.
pub fn parse_uncompressed(tree: &[u8]) -> Result<LevelData> {
    let mut reader = Reader::new(tree);
    let tag = reader.u8()?;
    ensure!(tag == TAG_COMPOUND, "level.dat root is not a compound");
    let _root_name = reader.string()?;
    let mut builder = Builder::default();
    read_payload(&mut reader, tag, 0, Scope::Root, &mut builder)?;
    // A complete root followed by arbitrary bytes is not a file this reader can
    // vouch for. Zero padding is tolerated because it carries no data.
    ensure!(
        tree[reader.pos..].iter().all(|byte| *byte == 0),
        "level.dat has trailing data after its root compound"
    );
    Ok(builder.finish())
}

fn read_payload(
    reader: &mut Reader<'_>,
    tag: u8,
    depth: u32,
    scope: Scope,
    builder: &mut Builder,
) -> Result<()> {
    ensure!(depth <= MAX_DEPTH, "level.dat nests deeper than 64 levels");
    match tag {
        1 => {
            reader.i8()?;
        }
        2 => {
            reader.i16()?;
        }
        TAG_INT => {
            reader.i32()?;
        }
        4 => {
            reader.i64()?;
        }
        5 => {
            reader.f32()?;
        }
        6 => {
            reader.f64()?;
        }
        7 => {
            let len = reader.i32()?;
            ensure!(len >= 0, "level.dat stores a negative byte array");
            reader.take(len as usize)?;
        }
        TAG_STRING => {
            reader.string()?;
        }
        9 => {
            let inner = reader.u8()?;
            let len = reader.i32()?;
            ensure!(inner <= 12, "level.dat list uses an unknown tag ({inner})");
            ensure!(inner != 0 || len == 0, "level.dat stores a list of end tags");
            ensure!(len >= 0 && len <= MAX_LIST_ITEMS, "level.dat stores an oversized list");
            for _ in 0..len {
                read_payload(reader, inner, depth + 1, Scope::Skip, builder)?;
            }
        }
        TAG_COMPOUND => loop {
            let inner = reader.u8()?;
            if inner == 0 {
                break;
            }
            let name = reader.string()?;
            read_named(reader, inner, depth + 1, scope, &name, builder)?;
        },
        11 => {
            let len = reader.i32()?;
            ensure!(len >= 0, "level.dat stores a negative int array");
            reader.take((len as usize).checked_mul(4).context("level.dat array overflow")?)?;
        }
        12 => {
            let len = reader.i32()?;
            ensure!(len >= 0, "level.dat stores a negative long array");
            reader.take((len as usize).checked_mul(8).context("level.dat array overflow")?)?;
        }
        other => anyhow::bail!("level.dat uses an unsupported tag ({other})"),
    }
    Ok(())
}

fn read_named(
    reader: &mut Reader<'_>,
    tag: u8,
    depth: u32,
    scope: Scope,
    name: &str,
    builder: &mut Builder,
) -> Result<()> {
    match (scope, name, tag) {
        (Scope::Root, "Data", TAG_COMPOUND) => read_payload(reader, tag, depth, Scope::Data, builder),
        // Only the version recorded under Data counts; a root-level compound with
        // the same name is a different value.
        (Scope::Data, "Version", TAG_COMPOUND) => read_payload(reader, tag, depth, Scope::Version, builder),
        (Scope::Data, "Player", TAG_COMPOUND) => read_payload(reader, tag, depth, Scope::Player, builder),
        (Scope::Data, "LevelName", TAG_STRING) => {
            builder.level.level_name = Some(reader.string()?);
            Ok(())
        }
        (Scope::Data, "GameType", TAG_INT) => {
            builder.level.game_type = Some(reader.i32()?);
            Ok(())
        }
        (Scope::Data, "hardcore", TAG_BYTE) => {
            builder.level.hardcore = Some(reader.i8()? != 0);
            Ok(())
        }
        (Scope::Data, "SpawnX", TAG_INT) => {
            builder.spawn[0] = Some(reader.i32()?);
            Ok(())
        }
        (Scope::Data, "SpawnY", TAG_INT) => {
            builder.spawn[1] = Some(reader.i32()?);
            Ok(())
        }
        (Scope::Data, "SpawnZ", TAG_INT) => {
            builder.spawn[2] = Some(reader.i32()?);
            Ok(())
        }
        (Scope::Player, "Pos", TAG_LIST) => {
            let inner = reader.u8()?;
            let len = reader.i32()?;
            ensure!(inner <= 12, "level.dat list uses an unknown tag ({inner})");
            ensure!(inner != 0 || len == 0, "level.dat stores a list of end tags");
            ensure!(len >= 0 && len <= MAX_LIST_ITEMS, "level.dat stores an oversized list");
            if inner == TAG_DOUBLE && len == 3 {
                let x = reader.f64()?;
                let y = reader.f64()?;
                let z = reader.f64()?;
                builder.player = Some([x, y, z]);
                return Ok(());
            }
            // Any other shape is some other value that happens to be called Pos.
            for _ in 0..len {
                read_payload(reader, inner, depth + 1, Scope::Skip, builder)?;
            }
            Ok(())
        }
        (Scope::Data, "Icon", TAG_STRING) => {
            builder.level.icon_base64 = Some(reader.string()?);
            Ok(())
        }
        (Scope::Version, "Name", TAG_STRING) => {
            builder.level.version_name = Some(reader.string()?);
            Ok(())
        }
        _ => read_payload(reader, tag, depth, Scope::Skip, builder),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn string(tag: u8, name: &str, value: &str) -> Vec<u8> {
        let mut out = vec![tag];
        out.extend((name.len() as u16).to_be_bytes());
        out.extend(name.as_bytes());
        out.extend((value.len() as u16).to_be_bytes());
        out.extend(value.as_bytes());
        out
    }

    fn int(name: &str, value: i32) -> Vec<u8> {
        let mut out = vec![TAG_INT];
        out.extend((name.len() as u16).to_be_bytes());
        out.extend(name.as_bytes());
        out.extend(value.to_be_bytes());
        out
    }

    fn byte(name: &str, value: i8) -> Vec<u8> {
        let mut out = vec![TAG_BYTE];
        out.extend((name.len() as u16).to_be_bytes());
        out.extend(name.as_bytes());
        out.push(value as u8);
        out
    }

    /// Root compound named "" with the given tree inside `Data`.
    fn level_file(data: &[u8]) -> Vec<u8> {
        let mut tree = vec![TAG_COMPOUND, 0, 0];
        tree.extend(data);
        tree.push(0);
        gzip(&tree)
    }

    fn data_compound(inner: &[u8]) -> Vec<u8> {
        let mut out = vec![TAG_COMPOUND];
        out.extend((4u16).to_be_bytes());
        out.extend(b"Data");
        out.extend(inner);
        out.push(0);
        out
    }

    fn gzip(tree: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(tree).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn reads_the_recorded_fields() {
        let mut inner = Vec::new();
        inner.extend(string(TAG_STRING, "LevelName", "Harbour"));
        inner.extend(int("GameType", 1));
        inner.extend(byte("hardcore", 0));
        inner.extend(int("SpawnX", 100));
        inner.extend(int("SpawnY", 64));
        inner.extend(int("SpawnZ", -20));
        let mut version = vec![TAG_COMPOUND];
        version.extend((7u16).to_be_bytes());
        version.extend(b"Version");
        version.extend(string(TAG_STRING, "Name", "1.21.4"));
        version.extend(int("Id", 4189));
        version.push(0);
        inner.extend(version);
        inner.extend(int("RandomSeed", 42));

        let level = parse_level_bytes(&level_file(&data_compound(&inner))).unwrap();
        assert_eq!(level.level_name.as_deref(), Some("Harbour"));
        assert_eq!(level.version_name.as_deref(), Some("1.21.4"));
        assert_eq!(level.game_type, Some(1));
        assert_eq!(level.hardcore, Some(false));
        assert_eq!(level.spawn, Some([100, 64, -20]));
        assert_eq!(level.icon_base64, None);
    }

    fn doubles(name: &str, values: [f64; 3]) -> Vec<u8> {
        let mut out = vec![TAG_LIST];
        out.extend((name.len() as u16).to_be_bytes());
        out.extend(name.as_bytes());
        out.push(TAG_DOUBLE);
        out.extend(3i32.to_be_bytes());
        for value in values {
            out.extend(value.to_be_bytes());
        }
        out
    }

    fn player_field(pos: [f64; 3]) -> Vec<u8> {
        let mut inner = doubles("Pos", pos);
        inner.push(0);
        let mut out = vec![TAG_COMPOUND];
        out.extend((6u16).to_be_bytes());
        out.extend(b"Player");
        out.extend(inner);
        out
    }

    #[test]
    fn reads_where_the_player_stood() {
        let inner = player_field([12.5, 70.0, -34.25]);
        let level = parse_level_bytes(&level_file(&data_compound(&inner))).unwrap();
        assert_eq!(level.player, Some([12.5, 70.0, -34.25]));
    }

    #[test]
    fn a_position_that_is_not_a_number_is_not_reported() {
        let inner = player_field([f64::NAN, 0.0, 0.0]);
        let level = parse_level_bytes(&level_file(&data_compound(&inner))).unwrap();
        assert_eq!(level.player, None);
    }

    #[test]
    fn a_pos_of_another_shape_is_not_a_position() {
        // Two doubles is not a position in a world.
        let mut pos = vec![TAG_LIST];
        pos.extend((3u16).to_be_bytes());
        pos.extend(b"Pos");
        pos.push(TAG_DOUBLE);
        pos.extend(2i32.to_be_bytes());
        pos.extend(1.0f64.to_be_bytes());
        pos.extend(2.0f64.to_be_bytes());
        pos.push(0);
        let mut inner = vec![TAG_COMPOUND];
        inner.extend((6u16).to_be_bytes());
        inner.extend(b"Player");
        inner.extend(pos);

        let level = parse_level_bytes(&level_file(&data_compound(&inner))).unwrap();
        assert_eq!(level.player, None);
    }

    #[test]
    fn partial_spawn_is_not_reported() {
        let mut inner = Vec::new();
        inner.extend(int("SpawnX", 100));
        inner.extend(int("SpawnY", 64));
        let level = parse_level_bytes(&level_file(&data_compound(&inner))).unwrap();
        assert_eq!(level.spawn, None);
    }

    #[test]
    fn unsupported_root_and_garbage_are_errors() {
        let mut tree = vec![TAG_STRING, 0, 0];
        tree.extend((3u16).to_be_bytes());
        tree.extend(b"abc");
        assert!(parse_level_bytes(&gzip(&tree)).is_err());
        assert!(parse_level_bytes(b"not gzip at all").is_err());
    }

    #[test]
    fn deep_nesting_is_refused() {
        let mut inner = Vec::new();
        for _ in 0..(MAX_DEPTH + 2) {
            inner.extend(vec![TAG_COMPOUND]);
            inner.extend((4u16).to_be_bytes());
            inner.extend(b"Deep");
        }
        for _ in 0..(MAX_DEPTH + 2) {
            inner.push(0);
        }
        assert!(parse_level_bytes(&level_file(&data_compound(&inner))).is_err());
    }

    fn raw_string_field(name: &str, value: &[u8]) -> Vec<u8> {
        let mut out = vec![TAG_STRING];
        out.extend((name.len() as u16).to_be_bytes());
        out.extend(name.as_bytes());
        out.extend((value.len() as u16).to_be_bytes());
        out.extend(value);
        out
    }

    /// Root compound with `Data` holding a single string field written as raw bytes.
    fn level_with_raw_name(bytes: &[u8]) -> Vec<u8> {
        let inner = raw_string_field("LevelName", bytes);
        let mut data = vec![TAG_COMPOUND];
        data.extend((4u16).to_be_bytes());
        data.extend(b"Data");
        data.extend(inner);
        data.push(0);
        let mut tree = vec![TAG_COMPOUND, 0, 0];
        tree.extend(data);
        tree.push(0);
        tree
    }

    #[test]
    fn reads_modified_utf8_names() {
        // Supplementary U+1F600 written as two encoded surrogates, and NUL as C0 80.
        let bytes = [0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80, 0xC0, 0x80, b'a'];
        let level = parse_uncompressed(&level_with_raw_name(&bytes)).unwrap();
        assert_eq!(level.level_name.as_deref(), Some("\u{1F600}\0a"));
    }

    #[test]
    fn trailing_data_after_the_root_is_refused() {
        let mut tree = level_with_raw_name(b"ok");
        tree.extend(b"garbage");
        assert!(parse_uncompressed(&tree).is_err());
        // Zero padding carries no data and is accepted.
        let mut padded = level_with_raw_name(b"ok");
        padded.extend([0u8; 8]);
        assert_eq!(parse_uncompressed(&padded).unwrap().level_name.as_deref(), Some("ok"));
    }

    #[test]
    fn root_level_version_is_not_recorded() {
        let mut inner = Vec::new();
        inner.extend(string(TAG_STRING, "LevelName", "Harbour"));
        let mut data = vec![TAG_COMPOUND];
        data.extend((4u16).to_be_bytes());
        data.extend(b"Data");
        data.extend(inner);
        data.push(0);
        let mut root_version = vec![TAG_COMPOUND];
        root_version.extend((7u16).to_be_bytes());
        root_version.extend(b"Version");
        root_version.extend(string(TAG_STRING, "Name", "999.0"));
        root_version.push(0);
        let mut tree = vec![TAG_COMPOUND, 0, 0];
        tree.extend(data);
        tree.extend(root_version);
        tree.push(0);
        assert_eq!(parse_uncompressed(&tree).unwrap().version_name, None);
    }

    #[test]
    fn empty_list_with_an_unknown_tag_is_refused() {
        let mut list = vec![9u8];
        list.extend((4u16).to_be_bytes());
        list.extend(b"List");
        list.push(200); // unknown element tag
        list.extend(0i32.to_be_bytes()); // empty
        let mut data = vec![TAG_COMPOUND];
        data.extend((4u16).to_be_bytes());
        data.extend(b"Data");
        data.extend(list);
        data.push(0);
        let mut tree = vec![TAG_COMPOUND, 0, 0];
        tree.extend(data);
        tree.push(0);
        assert!(parse_uncompressed(&tree).is_err());
    }

    #[test]
    fn truncated_tree_is_refused() {
        let mut inner = Vec::new();
        inner.extend(string(TAG_STRING, "LevelName", "Harbour"));
        let mut tree = vec![TAG_COMPOUND, 0, 0];
        tree.extend(data_compound(&inner));
        tree.truncate(tree.len() - 3);
        assert!(parse_uncompressed(&tree).is_err());
        // A corrupt gzip stream never reaches the reader.
        assert!(parse_level_bytes(b"\x1f\x8b\x08\x00not really gzip").is_err());
    }
}
