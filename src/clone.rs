use super::*;
use std::io::{Read, Seek, SeekFrom, Write};

// RustEmu creates local bases and relative QCOW2 overlays. Reject other chains
// instead of letting the new device keep reading disks from the source.
fn check_disk(path: &Path, base: Option<&str>) -> Result<()> {
    if !path.symlink_metadata()?.is_file() {
        return Err(format!("Expected a regular file at {}", path.display()).into());
    }
    let mut file = File::open(path)?;
    let mut header = [0; 20];
    file.read_exact(&mut header)?;
    if &header[..4] != b"QFI\xfb" {
        return if base.is_none() {
            Ok(())
        } else {
            Err("Invalid QCOW2 overlay".into())
        };
    }
    let offset = u64::from_be_bytes(header[8..16].try_into()?);
    let len = u32::from_be_bytes(header[16..20].try_into()?) as usize;
    if offset == 0 && len == 0 {
        return Ok(());
    }
    let expected = base.ok_or("Cannot clone a base disk with an external backing file")?;
    if len != expected.len() {
        return Err("Unsupported backing file path".into());
    }
    file.seek(SeekFrom::Start(offset))?;
    let mut name = vec![0; len];
    file.read_exact(&mut name)?;
    if name != expected.as_bytes() {
        return Err("Unexpected backing file".into());
    }
    Ok(())
}

impl Manager {
    fn device_dir(&self, name: &str) -> PathBuf {
        self.root.join(format!("rustemu_{name}.avd"))
    }

    pub(super) fn idle_lock(&self, name: &str) -> Result<File> {
        if !valid(name) {
            return Err("Invalid instance name".into());
        }
        let dir = self.device_dir(name);
        if !dir.symlink_metadata()?.is_dir() {
            return Err("Invalid device directory".into());
        }
        let guard = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("rustemu.lock"))?;
        guard
            .try_lock()
            .map_err(|_| "Another operation is in progress")?;
        if dir.join("hardware-qemu.ini.lock").try_exists()? {
            return Err("Wait for the emulator to finish shutting down".into());
        }
        Ok(guard)
    }

    pub(super) fn clone_device(&self, source: &str, name: &str) -> Result<String> {
        if !valid(name) {
            return Err("Use 1–40 lowercase ASCII letters, digits, - or _".into());
        }
        let _guard = self.idle_lock(source)?;
        let states = self.list()?;
        if !states.get(source).ok_or("Unknown source")?.is_empty() {
            return Err("Stop the source before cloning".into());
        }
        if states.contains_key(name) {
            return Err("Destination already exists".into());
        }
        self.copy_stopped(source, name)?;
        Ok(format!("Cloned {source} as {name}"))
    }

    fn copy_stopped(&self, source: &str, name: &str) -> Result<()> {
        let from = self.device_dir(source);
        let to = self.device_dir(name);
        let config = fs::read_to_string(from.join("config.ini"))?;
        let image = config
            .lines()
            .find_map(|s| s.strip_prefix("image.sysdir.1=system-images/"))
            .ok_or("Unsupported device configuration")?
            .trim_end_matches('/');
        if !self.images().iter().any(|i| i == image) {
            return Err("Reinstall the source Android image first".into());
        }
        let api = image.split('/').next().ok_or("Missing API level")?;
        let mut settings = String::new();
        for line in config.lines() {
            match line.split_once('=').map(|p| p.0) {
                Some(key @ ("AvdId" | "avd.ini.displayname")) => {
                    settings.push_str(&format!("{key}=rustemu_{name}"))
                }
                Some(key) if key.ends_with(".path") => {
                    return Err("Custom disk paths cannot be cloned".into());
                }
                _ => settings.push_str(line),
            }
            settings.push('\n');
        }
        fs::create_dir(&to)?;
        let copy = || -> Result<()> {
            fs::write(to.join("config.ini"), settings)?;
            // Without the SDK version markers the emulator can reset the overlays on first boot.
            for marker in ["qemu-version.txt", "version_num.cache", "bootcompleted.ini"] {
                let path = from.join(marker);
                if path.try_exists()? {
                    if !path.symlink_metadata()?.is_file() {
                        return Err("Invalid SDK marker".into());
                    }
                    fs::copy(path, to.join(marker))?;
                }
            }
            for base in [
                "userdata-qemu.img",
                "encryptionkey.img",
                "sdcard.img",
                "cache.img",
            ] {
                let overlay = format!("{base}.qcow2");
                let has_base = from.join(base).try_exists()?;
                if has_base {
                    check_disk(&from.join(base), None)?;
                    fs::copy(from.join(base), to.join(base))?;
                }
                if from.join(&overlay).try_exists()? {
                    if !has_base {
                        return Err("Missing disk base".into());
                    }
                    check_disk(&from.join(&overlay), Some(base))?;
                    fs::copy(from.join(&overlay), to.join(&overlay))?;
                }
            }
            if from.join("hardware-qemu.ini.lock").try_exists()? {
                return Err("Source started during clone".into());
            }
            let index = self.root.join(format!("rustemu_{name}.ini"));
            let mut file = File::create_new(&index)?;
            if let Err(e) = writeln!(
                file,
                "avd.ini.encoding=UTF-8\npath={}\ntarget={api}",
                to.display()
            ) {
                drop(file);
                let _ = fs::remove_file(index);
                return Err(e.into());
            }
            Ok(())
        };
        let result = copy();
        if result.is_err() {
            fs::remove_dir_all(&to)?;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clone_preserves_metadata_and_rejects_external_disks() -> Result<()> {
        let root = env::temp_dir().join(format!(
            "rustemu-copy-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir(&root)?;
        let m = Manager {
            sdk: root.join("sdk"),
            root: root.clone(),
        };
        let abi = if cfg!(target_arch = "aarch64") {
            "arm64-v8a"
        } else {
            "x86_64"
        };
        let image = format!("android-36/default/{abi}");
        let path = m.sdk.join("system-images").join(&image);
        fs::create_dir_all(&path)?;
        fs::write(path.join("system.img"), [])?;
        m.create(
            "original",
            1,
            Profile {
                image: &image,
                cores: 2,
                ram: 2048,
                screen: SCREENS[0],
            },
        )?;
        let source = m.device_dir("original");
        let guard = m.idle_lock("original")?;
        assert!(m.idle_lock("original").is_err());
        drop(guard);
        fs::write(source.join("qemu-version.txt"), "2")?;
        fs::write(source.join("version_num.cache"), "123")?;
        fs::write(source.join("userdata-qemu.img"), [1; 32])?;
        let overlay = source.join("userdata-qemu.img.qcow2");
        let make_overlay = |name: &str| {
            let mut data = b"QFI\xfb\0\0\0\x03".to_vec();
            data.extend(20u64.to_be_bytes());
            data.extend((name.len() as u32).to_be_bytes());
            data.extend(name.as_bytes());
            fs::write(&overlay, data)
        };
        make_overlay("../external.img")?;
        assert!(m.copy_stopped("original", "copy").is_err());
        let target = m.device_dir("copy");
        assert!(!target.exists() && !root.join("rustemu_copy.ini").exists());
        make_overlay("userdata-qemu.img")?;
        m.copy_stopped("original", "copy")?;
        assert_eq!(fs::read_to_string(target.join("qemu-version.txt"))?, "2");
        assert_eq!(fs::read_to_string(target.join("version_num.cache"))?, "123");
        assert!(fs::read_to_string(target.join("config.ini"))?.contains("AvdId=rustemu_copy\n"));
        assert!(!target.join("rustemu.lock").exists());
        fs::write(target.join("userdata-qemu.img"), [0; 32])?;
        assert_eq!(fs::read(source.join("userdata-qemu.img"))?, [1; 32]);
        assert!(m.copy_stopped("original", "copy").is_err());
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
