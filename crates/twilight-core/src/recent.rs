//! Read bounded destination artwork from Minecraft's local saves and server cache.
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{fs::File, io::Read, path::Path};

const LIMIT: u64 = 2 * 1024 * 1024;
const ICON_LIMIT: u64 = 32 * 1024;

pub struct SavedServer {
    pub address: String,
    pub name: String,
    pub icon: Option<String>,
}

fn png(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 24 || bytes.len() as u64 > ICON_LIMIT || !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || &bytes[12..16] != b"IHDR" { return None; }
    for offset in [16, 20] {
        if !(1..=256).contains(&u32::from_be_bytes(bytes[offset..offset + 4].try_into().ok()?)) { return None; }
    }
    Some(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
}

fn read_file(path: &Path, limit: u64) -> Option<Vec<u8>> {
    if path.canonicalize().ok()?.as_path() != path || !path.is_file() { return None; }
    let mut bytes = Vec::new();
    File::open(path).ok()?.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

pub fn world_icon(saves: &Path, folder: &str) -> Option<String> {
    png(&read_file(&saves.join(folder).join("icon.png"), ICON_LIMIT)?)
}

pub fn valid_address(address: &str) -> bool {
    !address.is_empty() && address.len() <= 255
        && address.bytes().any(|byte| byte.is_ascii_alphanumeric())
        && address.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".-_:[]".contains(&byte))
}

pub fn logged_address(value: &str) -> Option<String> {
    let value = value.trim();
    let address = if let Some((host, port)) = value.rsplit_once(", ") {
        let port: u16 = port.parse().ok()?;
        if host.contains(':') && !host.starts_with('[') { format!("[{host}]:{port}") }
        else { format!("{host}:{port}") }
    } else { value.to_owned() };
    if !valid_address(&address) { return None; }
    let address = address.to_ascii_lowercase();
    Some(address.strip_suffix(":25565").filter(|host| !host.contains(':') || host.ends_with(']'))
        .unwrap_or(&address).to_owned())
}

struct Nbt<'a>(&'a [u8]);

impl<'a> Nbt<'a> {
    fn take(&mut self, size: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(size)?;
        self.0 = tail;
        Some(head)
    }

    fn byte(&mut self) -> Option<u8> { Some(self.take(1)?[0]) }

    fn string(&mut self) -> Option<&'a [u8]> {
        let size = u16::from_be_bytes(self.take(2)?.try_into().ok()?);
        self.take(size.into())
    }

    fn count(&mut self) -> Option<usize> {
        i32::from_be_bytes(self.take(4)?.try_into().ok()?).try_into().ok()
    }

    fn skip(&mut self, kind: u8, depth: u8) -> Option<()> {
        if depth >= 24 { return None; }
        match kind {
            1..=6 => { self.take([1, 2, 4, 8, 4, 8][usize::from(kind - 1)])?; }
            7 | 11 | 12 => {
                let count = self.count()?;
                let width = match kind { 7 => 1, 11 => 4, _ => 8 };
                self.take(count.checked_mul(width)?)?;
            }
            8 => { self.string()?; }
            9 => {
                let item = self.byte()?;
                let count = self.count()?;
                if count > self.0.len() { return None; }
                for _ in 0..count { self.skip(item, depth + 1)?; }
            }
            10 => loop {
                let field = self.byte()?;
                if field == 0 { break; }
                self.string()?;
                self.skip(field, depth + 1)?;
            },
            _ => return None,
        }
        Some(())
    }

    fn server(&mut self) -> Option<SavedServer> {
        let mut row = SavedServer { address: String::new(), name: String::new(), icon: None };
        loop {
            let kind = self.byte()?;
            if kind == 0 { return Some(row); }
            let field = self.string()?;
            if kind != 8 { self.skip(kind, 0)?; continue; }
            let text = String::from_utf8_lossy(self.string()?);
            match field {
                b"name" => row.name = text.chars().take(128).collect(),
                b"ip" => row.address = logged_address(&text).unwrap_or_default(),
                b"icon" => {
                    let data = text.strip_prefix("data:image/png;base64,").unwrap_or(&text);
                    row.icon = STANDARD.decode(data).ok().and_then(|bytes| png(&bytes));
                }
                _ => {}
            }
        }
    }
}

fn parse_servers(bytes: &[u8]) -> Option<Vec<SavedServer>> {
    let mut nbt = Nbt(bytes);
    if nbt.byte()? != 10 { return None; }
    nbt.string()?;
    loop {
        let kind = nbt.byte()?;
        if kind == 0 { return Some(vec![]); }
        if nbt.string()? == b"servers" && kind == 9 {
            let item = nbt.byte()?;
            let count = nbt.count()?;
            if count == 0 { return Some(vec![]); }
            if item != 10 || count > 4096 { return None; }
            return (0..count).map(|_| nbt.server()).collect();
        }
        nbt.skip(kind, 0)?;
    }
}

pub fn saved_servers(home: &Path) -> Vec<SavedServer> {
    let Some(mut bytes) = read_file(&home.join("servers.dat"), LIMIT) else { return vec![] };
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut plain = Vec::new();
        if flate2::read::GzDecoder::new(bytes.as_slice()).take(LIMIT + 1).read_to_end(&mut plain).is_err()
            || plain.len() as u64 > LIMIT { return vec![]; }
        bytes = plain;
    }
    parse_servers(&bytes).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_server_nbt_and_normalizes_connector_logs() {
        let bytes = b"\x0a\0\0\x09\0\x07servers\x0a\0\0\0\x01\x08\0\x02ip\0\x0bexample.com\0\0";
        assert_eq!(parse_servers(bytes).unwrap()[0].address, "example.com");
        assert!(parse_servers(&bytes[..bytes.len()-2]).is_none());
        assert_eq!(logged_address("Example.com, 25565").as_deref(), Some("example.com"));
        assert_eq!(logged_address("::1, 25570").as_deref(), Some("[::1]:25570"));
    }
}
