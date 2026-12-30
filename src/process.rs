use std::process::Command;

/// Builds a `Command` for a host system tool with a clean environment.
///
/// When running from an AppImage, the AppImage runtime exports `PYTHONHOME`
/// and `PYTHONPATH` pointing into the AppImage's own AppDir (which contains
/// no real Python installation) and prepends its bundled library directories
/// to `LD_LIBRARY_PATH`. Every child process inherits these by default,
/// which breaks Python-based tools like protontricks outright ("Failed to
/// import encodings module") and risks other host binaries loading
/// mismatched bundled libraries instead of the system ones. Host tools we
/// shell out to must run as if launched normally, outside the AppImage.
#[cfg(target_os = "linux")]
pub fn host_command(program: &str) -> Command {
    let mut command = Command::new(program);
    command
        .env_remove("PYTHONHOME")
        .env_remove("PYTHONPATH")
        .env_remove("LD_LIBRARY_PATH");
    command
}

/// Starts a program that keeps running on its own. Windows refuses to start one
/// that is set to run as administrator (error 740), so then it asks the user.
pub(crate) fn spawn_detached(command: &mut Command) -> std::io::Result<()> {
    match command.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            Ok(())
        }
        #[cfg(windows)]
        Err(error) if error.raw_os_error() == Some(740) => spawn_elevated(command),
        Err(error) => Err(error),
    }
}

/// Starts a program as administrator, after Windows' own prompt.
#[cfg(windows)]
fn spawn_elevated(command: &Command) -> std::io::Result<()> {
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt, ptr::null};

    const SW_SHOWNORMAL: i32 = 1;

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            window: *mut core::ffi::c_void,
            verb: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }

    let wide = |text: &OsStr| text.encode_wide().chain([0]).collect::<Vec<u16>>();
    let arguments = command
        .get_args()
        .map(|argument| quote_argument(&argument.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(" ");
    let verb = wide(OsStr::new("runas"));
    let file = wide(command.get_program());
    let arguments = wide(OsStr::new(&arguments));
    let directory = command.get_current_dir().map(|path| wide(path.as_os_str()));
    // SAFETY: every string ends in NUL and lives until the call returns.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            arguments.as_ptr(),
            directory.as_ref().map_or(null(), |path| path.as_ptr()),
            SW_SHOWNORMAL,
        )
    };
    // Windows documents every value above 32 as success.
    if result > 32 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Quotes an argument the way Windows programs split their command line.
#[cfg(any(windows, test))]
fn quote_argument(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '"']) {
        return argument.to_owned();
    }
    let mut quoted = String::from("\"");
    let mut backslashes = 0;
    for character in argument.chars() {
        if character == '\\' {
            backslashes += 1;
            continue;
        }
        // Backslashes only need doubling in front of a quote.
        let count = if character == '"' {
            backslashes * 2 + 1
        } else {
            backslashes
        };
        quoted.extend(std::iter::repeat_n('\\', count));
        quoted.push(character);
        backslashes = 0;
    }
    quoted.extend(std::iter::repeat_n('\\', backslashes * 2));
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_arguments_for_windows() {
        for (argument, expected) in [
            ("ts3server://host?port=9987", "ts3server://host?port=9987"),
            (r"C:\a\b", r"C:\a\b"),
            ("", r#""""#),
            ("two words", r#""two words""#),
            (r"C:\my dir\", r#""C:\my dir\\""#),
            (r#"say "hi""#, r#""say \"hi\"""#),
            (r#"a\"b"#, r#""a\\\"b""#),
        ] {
            assert_eq!(quote_argument(argument), expected, "{argument}");
        }
    }

    /// Windows shows its administrator prompt, so it only runs on request.
    #[cfg(windows)]
    #[test]
    #[ignore = "asks for administrator rights"]
    fn starts_a_program_as_administrator() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("from here.txt");
        let target = temp.path().join("to there.txt");
        std::fs::write(&source, "copied").unwrap();
        let mut command = Command::new("cmd.exe");
        command
            .args(["/c", "copy", "from here.txt", "to there.txt"])
            .current_dir(temp.path());
        spawn_elevated(&command).unwrap();
        for _ in 0..100 {
            if std::fs::read_to_string(&target).is_ok_and(|text| text == "copied") {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        panic!("the program did not run");
    }
}
