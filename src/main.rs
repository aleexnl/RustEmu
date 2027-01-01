mod clone;
mod group;
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
#[cfg(feature = "desktop")]
mod desktop;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Clone)]
struct Manager {
    sdk: PathBuf,
    root: PathBuf,
}
#[derive(Clone, Copy)]
struct Profile<'a> {
    image: &'a str,
    cores: u32,
    ram: u32,
    screen: &'a str,
}
const SCREENS: [&str; 4] = ["720x1280", "1280x720", "1080x1920", "1920x1080"];
fn valid(s: &str) -> bool {
    (1..=40).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}
fn dirs(p: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
}
impl Manager {
    fn new() -> Result<Self> {
        let home = env::home_dir().ok_or("Missing home directory")?;
        let sdk = env::var_os("ANDROID_HOME")
            .or_else(|| env::var_os("ANDROID_SDK_ROOT"))
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                if cfg!(windows) {
                    env::var_os("LOCALAPPDATA")
                        .map(PathBuf::from)
                        .unwrap_or(home.join("AppData/Local"))
                        .join("Android/Sdk")
                } else if cfg!(target_os = "macos") {
                    home.join("Library/Android/sdk")
                } else {
                    home.join("Android/Sdk")
                }
            });
        let root = env::var_os("RUSTEMU_HOME")
            .map(PathBuf::from)
            .unwrap_or(home.join(".rustemu"));
        fs::create_dir_all(&root)?;
        Ok(Self {
            sdk,
            root: std::path::absolute(root)?,
        })
    }
    fn images(&self) -> Vec<String> {
        let base = self.sdk.join("system-images");
        let mut images = vec![];
        for api in dirs(&base) {
            for tag in dirs(&api) {
                for arch in dirs(&tag) {
                    if arch.join("system.img").is_file()
                        && arch.ends_with(if cfg!(target_arch = "aarch64") {
                            "arm64-v8a"
                        } else {
                            "x86_64"
                        })
                    {
                        images.push(
                            arch.strip_prefix(&base)
                                .unwrap()
                                .to_string_lossy()
                                .replace('\\', "/"),
                        );
                    }
                }
            }
        }
        images.sort();
        images
    }
    fn create(&self, name: &str, count: u32, profile: Profile<'_>) -> Result<Vec<String>> {
        let Profile {
            image,
            cores,
            ram,
            screen,
        } = profile;
        if !(1..=32).contains(&count) || !SCREENS.contains(&screen) {
            return Err("Choose 1–32 devices and a supported screen size".into());
        }
        if !valid(name) {
            return Err("Use 1–40 lowercase ASCII letters, digits, - or _".into());
        }
        if !(1..=16).contains(&cores) || !(1536..=16384).contains(&ram) {
            return Err("Choose 1–16 cores and 1536–16384 MiB".into());
        }
        if !self.images().iter().any(|i| i == image) {
            return Err("Unknown image. Run rustemu images".into());
        }
        let names: Vec<_> = (1..=count)
            .map(|i| {
                if count == 1 {
                    name.into()
                } else {
                    format!("{name}-{i:02}")
                }
            })
            .collect();
        for id in &names {
            if !valid(id) {
                return Err("Shorten the name to allow a numeric suffix".into());
            }
            for ext in ["avd", "ini"] {
                if self.root.join(format!("rustemu_{id}.{ext}")).try_exists()? {
                    return Err(format!("{id} already exists").into());
                }
            }
        }
        for (i, id) in names.iter().enumerate() {
            self.write_device(id, profile)
                .map_err(|e| format!("Created {i} of {count}. Failed to create {id} ({e})"))?;
        }
        Ok(names)
    }
    fn write_device(&self, name: &str, profile: Profile<'_>) -> Result<()> {
        let Profile {
            image,
            cores,
            ram,
            screen,
        } = profile;
        let (width, height) = screen.split_once('x').ok_or("Invalid screen")?;
        let density = if width == "1080" || height == "1080" {
            480
        } else {
            320
        };
        let parts: Vec<_> = image.split('/').collect();
        let [api, tag, abi] = parts[..] else {
            return Err("Invalid image".into());
        };
        let id = format!("rustemu_{name}");
        let dir = self.root.join(format!("{id}.avd"));
        fs::create_dir(&dir)?;
        let config = format!(
            "AvdId={id}
avd.ini.displayname={id}
image.sysdir.1=system-images/{image}/
abi.type={abi}
tag.id={tag}
tag.display={tag}
hw.cpu.arch={}
hw.cpu.ncore={cores}
hw.ramSize={ram}
hw.lcd.width={width}
hw.lcd.height={height}
hw.initialOrientation={}
hw.lcd.density={density}
hw.keyboard=yes
hw.gpu.enabled=yes
hw.gpu.mode=auto
disk.dataPartition.size=6G
PlayStore.enabled={}
",
            if abi == "arm64-v8a" { "arm64" } else { abi },
            if width.parse::<u32>()? > height.parse::<u32>()? {
                "landscape"
            } else {
                "portrait"
            },
            tag.contains("playstore")
        );
        fs::write(dir.join("config.ini"), config)?;
        use std::io::Write;
        writeln!(
            File::create_new(self.root.join(format!("{id}.ini")))?,
            "avd.ini.encoding=UTF-8\npath={}\ntarget={api}",
            dir.display()
        )?;
        Ok(())
    }
    fn tool(&self, path: &str) -> Command {
        let mut cmd = Command::new(self.sdk.join(format!("{path}{}", env::consts::EXE_SUFFIX)));
        cmd.env("ANDROID_HOME", &self.sdk)
            .env("ANDROID_AVD_HOME", &self.root);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        cmd
    }
    fn adb(&self, args: &[&str]) -> Result<String> {
        let out = self
            .tool("platform-tools/adb")
            .args(args)
            .output()
            .map_err(|e| format!("Check platform-tools in {} ({e})", self.sdk.display()))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).into_owned().into());
        }
        Ok(String::from_utf8(out.stdout)?)
    }
    // ADB is shared by all SDK users and RustEmu homes. Match the directory
    // reported by the emulator, since AVD names alone can collide.
    fn local_device(&self, reply: &str) -> Option<String> {
        let path = Path::new(reply.lines().next()?.trim_end());
        if !path.is_absolute() {
            return None;
        }
        let name = path
            .file_name()?
            .to_str()?
            .strip_prefix("rustemu_")?
            .strip_suffix(".avd")?;
        if !valid(name)
            || path.parent()?.canonicalize().ok()? != self.root.canonicalize().ok()?
            || !path.symlink_metadata().ok()?.is_dir()
        {
            return None;
        }
        Some(name.to_string())
    }
    fn list(&self) -> Result<BTreeMap<String, String>> {
        let mut states = BTreeMap::new();
        for entry in fs::read_dir(&self.root)? {
            let file = entry?.file_name();
            if let Some(name) = file
                .to_str()
                .and_then(|s| s.trim_end().strip_prefix("rustemu_"))
                .and_then(|s| s.strip_suffix(".ini"))
                .filter(|s| valid(s))
            {
                states.insert(name.to_string(), String::new());
            }
        }
        if !states.is_empty() {
            for line in self.adb(&["devices"])?.lines() {
                let mut fields = line.split_whitespace();
                if let Some(serial) = fields.next().filter(|s| s.starts_with("emulator-"))
                    && let Ok(reply) = self.adb(&["-s", serial, "emu", "avd", "path"])
                    && let Some(name) = self.local_device(&reply)
                    && let Some(state) = states.get_mut(&name)
                {
                    *state = serial.into();
                }
            }
        }
        Ok(states)
    }
    fn action(&self, name: &str, op: &str, apk: Option<&str>) -> Result<String> {
        let states = self.list()?;
        let serial = states.get(name).ok_or("Unknown instance")?;
        self.action_at(name, serial, op, apk)
    }
    fn action_at(&self, name: &str, serial: &str, op: &str, apk: Option<&str>) -> Result<String> {
        match op {
            "start" | "headless" => {
                if !serial.is_empty() {
                    return Err("Already running".into());
                }
                let _guard = self.idle_lock(name)?;
                let log = self.root.join(format!("{name}.log"));
                let output = File::options().create(true).append(true).open(&log)?;
                let mut cmd = self.tool("emulator/emulator");
                cmd.arg("-avd").arg(format!("rustemu_{name}")).args([
                    "-no-metrics",
                    "-crash-report-mode",
                    "disabled",
                    "-no-snapshot",
                    "-no-boot-anim",
                ]);
                if op == "headless" {
                    cmd.args(["-no-window", "-no-audio"]);
                }
                let mut child = cmd
                    .stdin(Stdio::null())
                    .stdout(output.try_clone()?)
                    .stderr(output)
                    .spawn()?;
                let lock = self
                    .root
                    .join(format!("rustemu_{name}.avd/hardware-qemu.ini.lock"));
                for _ in 0..100 {
                    if let Some(status) = child.try_wait()? {
                        if !status.success() {
                            return Err(format!("Launch failed. Check {}", log.display()).into());
                        }
                        break;
                    }
                    if lock.exists() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                Ok(format!("Launching {name} • {}", log.display()))
            }
            _ if serial.is_empty() => Err("Instance is offline".into()),
            "stop" => self.adb(&["-s", serial, "emu", "kill"]),
            "install" => self.adb(&[
                "-s",
                serial,
                "install",
                "-r",
                Path::new(apk.ok_or("Provide APK path")?)
                    .canonicalize()?
                    .to_str()
                    .ok_or("Invalid path")?,
            ]),
            _ => Err("Unknown action".into()),
        }
    }
}
fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let m = Manager::new()?;
    match args.first().map(String::as_str) {
        #[cfg(feature = "desktop")]
        None => return desktop::run(m),
        Some("group") if args.len() >= 3 => {
            let names = args[1].split(',').map(str::to_string).collect::<Vec<_>>();
            println!("{}", m.group(&names, &args[2], &args[3..])?);
        }
        Some("clone") if args.len() == 3 => println!("{}", m.clone_device(&args[1], &args[2])?),
        Some("images") => println!("{}", m.images().join("\n")),
        Some("list") => {
            for (name, serial) in m.list()? {
                println!(
                    "{name}\t{}",
                    if serial.is_empty() {
                        "offline"
                    } else {
                        &serial
                    }
                )
            }
        }
        Some("create") if (3..=7).contains(&args.len()) => {
            let profile = Profile {
                image: &args[2],
                cores: args.get(3).map_or(Ok(2), |s| s.parse())?,
                ram: args.get(4).map_or(Ok(2048), |s| s.parse())?,
                screen: args.get(5).map_or(SCREENS[0], String::as_str),
            };
            for name in m.create(&args[1], args.get(6).map_or(Ok(1), |s| s.parse())?, profile)? {
                println!("{name}");
            }
        }
        Some(op @ ("start" | "headless" | "stop" | "install")) if args.len() >= 2 => println!(
            "{}",
            m.action(&args[1], op, args.get(2).map(String::as_str))?
        ),
        _ => println!(
            "rustemu images | list | create NAME IMAGE [CORES RAM_MiB SCREEN COUNT] | clone SOURCE NAME | start NAME | headless NAME | stop NAME | install NAME APK | group NAME,NAME OP [ARGS]"
        ),
    }
    Ok(())
}

#[cfg(test)]
mod tests;
