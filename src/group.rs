use super::*;
use std::collections::BTreeSet;

fn input_args(op: &str, args: &[String]) -> Result<Vec<String>> {
    let key = match op {
        "home" => Some("KEYCODE_HOME"),
        "back" => Some("KEYCODE_BACK"),
        "recent" => Some("KEYCODE_APP_SWITCH"),
        "settings" => Some("KEYCODE_SETTINGS"),
        _ => None,
    };
    if let Some(key) = key
        && args.is_empty()
    {
        return Ok(vec!["keyevent".into(), key.into()]);
    }
    if !matches!((op, args.len()), ("tap", 2) | ("swipe", 5)) {
        return Err(
            "Expected home, back, recent, settings, tap X Y or swipe X1 Y1 X2 Y2 MS".into(),
        );
    }
    let mut out = vec![op.to_owned()];
    for (i, s) in args.iter().enumerate() {
        let n = s.parse::<u16>()?;
        if (i == 4 && !(1..=10000).contains(&n)) || (i < 4 && n > 16383) {
            return Err("Coordinate or duration out of range".into());
        }
        out.push(n.to_string());
    }
    Ok(out)
}

fn targets<'a>(
    states: &'a BTreeMap<String, String>,
    names: &'a [String],
    launch: bool,
) -> Result<Vec<(&'a str, &'a str)>> {
    if !(1..=32).contains(&names.len()) {
        return Err("Select 1–32 instances".into());
    }
    let mut seen = BTreeSet::new();
    let mut targets = Vec::new();
    for name in names {
        if !seen.insert(name) {
            return Err(format!("Duplicate selection {name}").into());
        }
        let serial = states
            .get(name)
            .ok_or_else(|| format!("Unknown instance {name}"))?;
        if serial.is_empty() != launch {
            return Err(format!(
                "{name} is {}",
                if launch { "already running" } else { "offline" }
            )
            .into());
        }
        targets.push((name.as_str(), serial.as_str()));
    }
    Ok(targets)
}

impl Manager {
    pub(super) fn group(&self, names: &[String], op: &str, args: &[String]) -> Result<String> {
        let launch = matches!(op, "start" | "headless");
        let input = match op {
            "start" | "headless" | "stop" if args.is_empty() => None,
            "install" if args.len() == 1 && Path::new(&args[0]).is_file() => None,
            "install" => return Err("Choose an existing APK file".into()),
            _ => Some(input_args(op, args)?),
        };
        let states = self.list()?;
        let devices = targets(&states, names, launch)?;
        let mut errors = Vec::new();
        // Keep simultaneous cold boots bounded. Fan out input in one wave.
        for batch in devices.chunks(if launch { 2 } else { 32 }) {
            std::thread::scope(|scope| {
                let mut handles = Vec::new();
                for &(name, serial) in batch {
                    let input = &input;
                    handles.push((
                        name,
                        scope.spawn(move || {
                            let result = if let Some(action) = input {
                                let mut command = vec!["-s", serial, "shell", "input"];
                                command.extend(action.iter().map(String::as_str));
                                self.adb(&command)
                            } else {
                                self.action_at(name, serial, op, args.first().map(String::as_str))
                            };
                            result.map(|_| ()).map_err(|e| e.to_string())
                        }),
                    ));
                }
                for (name, job) in handles {
                    if let Err(e) = job.join().unwrap_or_else(|_| Err("Worker stopped".into())) {
                        errors.push(format!("{name} ({e})"));
                    }
                }
            });
        }
        if !errors.is_empty() {
            return Err(format!(
                "{} of {} failed • {}",
                errors.len(),
                names.len(),
                errors.join(", ")
            )
            .into());
        }
        Ok(format!("Sent {op} to {} device(s)", names.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_selection_and_preflight() {
        let states = BTreeMap::from([
            ("a".into(), "emulator-5554".into()),
            ("b".into(), "emulator-5556".into()),
            ("c".into(), String::new()),
        ]);
        assert_eq!(
            targets(&states, &["b".into()], false).unwrap(),
            [("b", "emulator-5556")]
        );
        assert!(targets(&states, &["c".into()], true).is_ok());
        for selection in [
            vec![],
            vec!["a".into(), "a".into()],
            vec!["a".into(), "c".into()],
            vec!["unknown".into()],
        ] {
            assert!(targets(&states, &selection, false).is_err());
        }
    }
    #[test]
    fn accepts_only_known_gestures() {
        assert_eq!(
            input_args("tap", &["0004".into(), "3".into()]).unwrap(),
            ["tap", "4", "3"]
        );
        assert!(input_args("home", &["2".into()]).is_err());
        assert!(input_args("tap", &["3".into(), "4;ls".into()]).is_err());
        assert!(input_args("swipe", &vec!["0".into(); 5]).is_err());
        assert!(input_args("anything", &[]).is_err());
    }
}
