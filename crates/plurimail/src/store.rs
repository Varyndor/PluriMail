// Bu dosyaya uygulanan AGPL-3.0 ek koşulları depo kökündeki NOTICE.md dosyasındadır.

use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn open(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    pub fn write_part(&self, account: &str, folder: &str, uid: &str, part: &str, bytes: &[u8], limit: u64) -> Result<(), String> {
        if bytes.len() as u64 > limit { return Err("Ek çok büyük.".to_string()); }
        for value in [account, folder, uid, part] { check(value)?; }
        let dir = self.root.join("mail").join(account).join(folder).join(uid).join("attach");
        fs::create_dir_all(&dir).map_err(|_| "dizin açılamadı".to_string())?;
        let partial = dir.join(format!("{part}.partial"));
        fs::write(&partial, bytes).map_err(|_| "dosya açılamadı".to_string())?;
        fs::rename(&partial, dir.join(part)).map_err(|_| "dosya yerine konamadı".to_string())
    }

    pub fn write_body(
        &self,
        account: &str,
        folder: &str,
        uidvalidity: &str,
        uid: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        for part in [account, folder, uidvalidity, uid] {
            check(part)?;
        }
        let dir = self
            .root
            .join("mail")
            .join(account)
            .join(folder)
            .join(uidvalidity)
            .join(uid);
        fs::create_dir_all(&dir).map_err(|_| "dizin açılamadı".to_string())?;

        let final_path = dir.join("body");
        let partial = dir.join("body.partial");
        {
            let mut file = fs::File::create(&partial).map_err(|_| "dosya açılamadı".to_string())?;
            file.write_all(bytes).map_err(|_| "dosya yazılamadı".to_string())?;
            file.sync_all().map_err(|_| "dosya yazılamadı".to_string())?;
        }
        fs::rename(&partial, &final_path).map_err(|_| "dosya yerine konamadı".to_string())
    }

    pub fn read_body(&self, account: &str, folder: &str, validity: &str, uid: &str) -> Result<Option<String>, String> {
        for part in [account, folder, validity, uid] { check(part)?; }
        let path = self.root.join("mail").join(account).join(folder).join(validity).join(uid).join("body");
        if !path.is_file() { return Ok(None); }
        Ok(Some(fs::read_to_string(path).map_err(|_| "dosya okunamadı".to_string())?))
    }

    pub fn move_bodies(&self, rows: &[(String, String, i64, i64, String)]) -> Result<Vec<(String, String, i64, i64)>, String> {
        let mut moved = Vec::new();
        for (account, folder, validity, uid, body) in rows {
            self.write_body(account, folder, &validity.to_string(), &uid.to_string(), body.as_bytes())?;
            let stored = self.read_body(account, folder, &validity.to_string(), &uid.to_string())?.unwrap_or_default();
            if stored == *body { moved.push((account.clone(), folder.clone(), *validity, *uid)); }
        }
        Ok(moved)
    }

    pub fn sweep(&self) -> Result<(), String> {
        let mail = self.root.join("mail");
        if !mail.exists() {
            return Ok(());
        }
        let mut partials = Vec::new();
        collect(&mail, &mut partials)?;
        if partials.is_empty() {
            return Ok(());
        }
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "saat okunamadı".to_string())?
            .as_millis();
        let trash = self.root.join("trash").join(stamp.to_string());
        for (index, partial) in partials.iter().enumerate() {
            let dest = trash.join(index.to_string());
            fs::create_dir_all(&dest).map_err(|_| "çöp açılamadı".to_string())?;
            let name = partial.file_name().ok_or("ad yok")?;
            fs::rename(partial, dest.join(name)).map_err(|_| "çöpe taşınamadı".to_string())?;
        }
        Ok(())
    }
}

fn check(part: &str) -> Result<(), String> {
    if part.is_empty() || part.contains('/') || part.contains('\\') {
        return Err("kimlik geçersiz".to_string());
    }
    let path = Path::new(part);
    if path.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err("kimlik geçersiz".to_string());
    }
    Ok(())
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|_| "dizin okunamadı".to_string())? {
        let path = entry.map_err(|_| "dizin okunamadı".to_string())?.path();
        if path.is_dir() {
            collect(&path, out)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("partial") {
            out.push(path);
        }
    }
    Ok(())
}
