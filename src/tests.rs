use super::*;

#[test]
fn rejects_paths_and_control_characters() {
    for input in [
        "",
        "../other",
        "a/b",
        "a\\b",
        "a\nx=y",
        "Alpha",
        "a b",
        &"x".repeat(41),
    ] {
        assert!(!valid(input));
    }
    assert!(valid("test-01_a"));
}

#[test]
fn creates_distinct_devices_without_overwriting_data() -> Result<()> {
    let root = env::temp_dir().join(format!(
        "rustemu-test-{}-{}",
        std::process::id(),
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
    assert_eq!(m.images(), vec![image.clone()]);
    let profile = Profile {
        image: &image,
        cores: 2,
        ram: 2048,
        screen: "1280x720",
    };
    for invalid in [
        Profile {
            image: "../bad",
            ..profile
        },
        Profile {
            cores: 0,
            ..profile
        },
        Profile {
            ram: 512,
            ..profile
        },
        Profile {
            screen: "bad",
            ..profile
        },
    ] {
        assert!(m.create("a", 1, invalid).is_err());
    }
    for count in [0, 33] {
        assert!(m.create("a", count, profile).is_err());
    }
    m.create("a", 1, profile)?;
    let dir = root.join("rustemu_a.avd");
    assert_eq!(
        m.local_device(&format!("{}\r\r\nOK\r\n", dir.display()))
            .as_deref(),
        Some("a")
    );
    let other = root.join("other/rustemu_a.avd");
    fs::create_dir_all(&other)?;
    assert!(m.local_device(other.to_str().unwrap()).is_none());
    assert!(m.local_device("rustemu_a.avd").is_none());
    m.create(
        "b",
        1,
        Profile {
            cores: 4,
            ram: 4096,
            ..profile
        },
    )?;
    assert!(
        m.create(
            "a",
            1,
            Profile {
                ram: 4096,
                ..profile
            }
        )
        .is_err()
    );
    m.create("busy-02", 1, profile)?;
    assert!(m.create("busy", 2, profile).is_err());
    assert!(!root.join("rustemu_busy-01.avd").exists());
    assert_eq!(m.create("batch", 2, profile)?, ["batch-01", "batch-02"]);
    let config = fs::read_to_string(root.join("rustemu_batch-02.avd/config.ini"))?;
    assert!(config.contains("hw.lcd.width=1280\nhw.lcd.height=720"));
    for (name, ram) in [("a", 2048), ("b", 4096)] {
        let dir = root.join(format!("rustemu_{name}.avd"));
        assert!(
            fs::read_to_string(dir.join("config.ini"))?.contains(&format!("hw.ramSize={ram}\n"))
        );
        assert!(
            fs::read_to_string(root.join(format!("rustemu_{name}.ini")))?
                .contains(&dir.display().to_string())
        );
    }
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
#[ignore = "requires accelerated Android SDK and RUSTEMU_TEST_IMAGE"]
fn boot_pair() -> Result<()> {
    use std::time::{Duration, Instant};
    let image = env::var("RUSTEMU_TEST_IMAGE")?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let prefix = format!("test-{nonce}");
    let root = env::temp_dir().join(format!("rustemu-{nonce}"));
    let mut m = Manager::new()?;
    fs::create_dir(&root)?;
    m.root = root.clone();
    let names = m.create(
        &prefix,
        2,
        Profile {
            image: &image,
            cores: 2,
            ram: 2048,
            screen: "1280x720",
        },
    )?;
    let timeout = env::var("RUSTEMU_TEST_TIMEOUT_SECS").map_or(Ok(240), |s| s.parse::<u64>())?;
    let wait = |probe: &dyn Fn() -> bool| -> Result<()> {
        let start = Instant::now();
        while !probe() {
            if start.elapsed() > Duration::from_secs(timeout) {
                return Err(format!("Timed out. Inspect logs in {}", root.display()).into());
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        Ok(())
    };
    let ready = |serial: &str| {
        !serial.is_empty()
            && m.adb(&["-s", serial, "shell", "getprop", "sys.boot_completed"])
                .is_ok_and(|v| v.trim() == "1")
    };
    let run = || -> Result<()> {
        println!("{}", m.group(&names, "headless", &[])?);
        wait(&|| {
            m.list()
                .is_ok_and(|states| names.iter().all(|n| ready(&states[n])))
        })?;
        let states = m.list()?;
        let a = &states[&names[0]];
        let b = &states[&names[1]];
        if a == b {
            return Err("Both names resolved to one device".into());
        }
        for serial in [a, b] {
            let size = m.adb(&["-s", serial, "shell", "wm", "size"])?;
            println!("{serial} {size}");
            if !size.contains("1280x720") {
                return Err("Unexpected screen resolution".into());
            }
        }
        m.group(&names, "home", &[])?;
        let marker = "/data/local/tmp/rustemu-test";
        m.adb(&["-s", a, "shell", "touch", marker])?;
        for (serial, expected) in [(a, "present"), (b, "absent")] {
            let state = m.adb(&[
                "-s",
                serial,
                "shell",
                "if test -f /data/local/tmp/rustemu-test; then echo present; else echo absent; fi",
            ])?;
            if state.trim() != expected {
                return Err("Storage isolation failed".into());
            }
        }
        m.adb(&["-s", a, "shell", "sync"])?;
        m.action(&names[0], "stop", None)?;
        wait(&|| {
            m.list()
                .is_ok_and(|s| s[&names[0]].is_empty() && ready(&s[&names[1]]))
        })?;
        m.action(&names[1], "stop", None)?;
        wait(&|| {
            names.iter().all(|n| m.idle_lock(n).is_ok())
                && m.list().is_ok_and(|s| s.values().all(String::is_empty))
        })?;
        let copy = format!("{prefix}-copy");
        println!("{}", m.clone_device(&names[0], &copy)?);
        for n in [&names[0], &copy] {
            m.action(n, "headless", None)?;
        }
        wait(&|| {
            m.list()
                .is_ok_and(|s| ready(&s[&names[0]]) && ready(&s[&copy]))
        })?;
        let devices = m.list()?;
        let original = &devices[&names[0]];
        let cloned = &devices[&copy];
        m.adb(&["-s", cloned, "shell", "ls", marker])?;
        m.adb(&["-s", cloned, "shell", "touch", "/data/local/tmp/copy-only"])?;
        m.adb(&[
            "-s",
            original,
            "shell",
            "test",
            "!",
            "-e",
            "/data/local/tmp/copy-only",
        ])?;
        println!("Verified clone data and independent writes");
        Ok(())
    };
    let result = run();
    for (name, serial) in m.list()? {
        if !serial.is_empty() {
            m.action(&name, "stop", None)?;
        }
    }
    wait(&|| m.list().is_ok_and(|s| s.values().all(String::is_empty)))?;
    result?;
    // Allow the emulator to release disk handles after ADB disconnects.
    std::thread::sleep(Duration::from_secs(5));
    fs::remove_dir_all(root)?;
    Ok(())
}
