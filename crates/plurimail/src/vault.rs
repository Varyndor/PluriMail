// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};

const VERSION: &str = "1";

pub struct Vault {
    key: Key<Aes256Gcm>,
}

impl Vault {
    pub fn new(key: &[u8; 32]) -> Self {
        Self {
            key: (*key).into(),
        }
    }

    pub fn seal(&self, plain: &str) -> Result<String, String> {
        let cipher = Aes256Gcm::new(&self.key);
        let mut nonce_bytes = [0u8; 12];
        getrandom::fill(&mut nonce_bytes).map_err(|_| "kasa yazılamadı".to_string())?;
        let nonce = Nonce::try_from(&nonce_bytes[..]).map_err(|_| "kasa yazılamadı".to_string())?;
        let cipher_text = cipher
            .encrypt(&nonce, plain.as_bytes())
            .map_err(|_| "kasa yazılamadı".to_string())?;
        Ok(format!(
            "{VERSION}:{}:{}",
            hex(&nonce),
            hex(&cipher_text)
        ))
    }

    pub fn open(&self, stored: &str) -> Result<String, String> {
        let mut parts = stored.split(':');
        let version = parts.next().ok_or("çözülemedi")?;
        if version != VERSION {
            return Err(format!("bilinmeyen sürüm: {version}"));
        }
        let nonce = unhex(parts.next().ok_or("çözülemedi")?)?;
        let cipher_text = unhex(parts.next().ok_or("çözülemedi")?)?;
        if parts.next().is_some() || nonce.len() != 12 {
            return Err("çözülemedi".to_string());
        }

        let cipher = Aes256Gcm::new(&self.key);
        let nonce = Nonce::try_from(nonce.as_slice()).map_err(|_| "çözülemedi".to_string())?;
        let plain = cipher
            .decrypt(&nonce, Payload { msg: &cipher_text, aad: &[] })
            .map_err(|_| "çözülemedi".to_string())?;
        String::from_utf8(plain).map_err(|_| "çözülemedi".to_string())
    }
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0xf) as usize] as char);
    }
    out
}

fn unhex(text: &str) -> Result<Vec<u8>, String> {
    if text.len() % 2 != 0 {
        return Err("çözülemedi".to_string());
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let high = from_hex(bytes[index])?;
        let low = from_hex(bytes[index + 1])?;
        out.push((high << 4) | low);
        index += 2;
    }
    Ok(out)
}

fn from_hex(byte: u8) -> Result<u8, String> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err("çözülemedi".to_string()),
    }
}
