//! Lightweight cross-platform desktop notifications (e.g. when a long
//! repository sync finishes in the background). No-op during tests.

/// Sends a best-effort desktop notification. Never blocks the caller.
pub fn send(title: &str, body: &str) {
    if cfg!(test) || std::env::var_os("STEPOFF_NO_NOTIFICATIONS").is_some() {
        return;
    }
    let title = sanitize(title);
    let body = sanitize(body);
    std::thread::spawn(move || {
        send_platform(&title, &body);
    });
}

fn sanitize(text: &str) -> String {
    text.chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .take(240)
        .collect()
}

#[cfg(target_os = "linux")]
fn send_platform(title: &str, body: &str) {
    use std::process::Stdio;
    let _ = crate::process::host_command("notify-send")
        .args(["--app-name=Stepoff", "--icon=stepoff", title, body])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(windows)]
fn send_platform(title: &str, body: &str) {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let xml_escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;")
    };
    let ps_escape = |s: &str| s.replace('\'', "''");
    let xml = format!(
        "<toast><visual><binding template='ToastText02'><text id='1'>{}</text><text id='2'>{}</text></binding></visual></toast>",
        xml_escape(title),
        xml_escape(body)
    );
    let script = format!(
        "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null; \
         [Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null; \
         $doc = New-Object Windows.Data.Xml.Dom.XmlDocument; \
         $doc.LoadXml('{}'); \
         $toast = [Windows.UI.Notifications.ToastNotification]::new($doc); \
         [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('Stepoff').Show($toast)",
        ps_escape(&xml)
    );
    let _ = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(any(target_os = "linux", windows)))]
fn send_platform(_title: &str, _body: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_control_chars_and_bounds_length() {
        let cleaned = sanitize("Sync\ndone\t\r\0!");
        assert!(!cleaned.chars().any(char::is_control));
        assert_eq!(sanitize(&"a".repeat(500)).len(), 240);
    }
}
