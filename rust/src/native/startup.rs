use std::path::Path;

// None is unregistered. A disabled task is an explicit user choice.
pub(crate) fn state(name: &str) -> windows::core::Result<Option<bool>> {
    use windows::{
        core::{BSTR, HRESULT},
        Win32::{
            Foundation::ERROR_FILE_NOT_FOUND,
            System::{
                Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
                TaskScheduler::{ITaskService, TaskScheduler},
                Variant::VARIANT,
            },
        },
    };
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let local = VARIANT::default();
        service.Connect(&local, &local, &local, &local)?;
        let root = service.GetFolder(&BSTR::from(r"\"))?;
        match root.GetTask(&BSTR::from(name)) {
            Ok(task) => Ok(Some(task.Enabled()?.as_bool())),
            Err(e) if e.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

// Task Scheduler takes one Windows command line, unlike Command::arg. For
// each quote (including the closing quote), double the preceding backslashes.
fn quoted_argument(value: &str) -> String {
    let mut result = String::from("\"");
    let mut slashes = 0;
    for c in value.chars() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        if c == '"' {
            slashes = 2 * slashes + 1;
        }
        result.extend(std::iter::repeat_n('\\', slashes));
        slashes = 0;
        result.push(c);
    }
    result.extend(std::iter::repeat_n('\\', 2 * slashes));
    result.push('"');
    result
}

pub(crate) fn document(executable: &Path, data: &Path, sid: &str) -> String {
    let escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?><Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task"><Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{sid}</UserId></LogonTrigger></Triggers><Principals><Principal id="User"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals><Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><Enabled>true</Enabled><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>5</Priority></Settings><Actions Context="User"><Exec><Command>{}</Command><Arguments>{}</Arguments><WorkingDirectory>{}</WorkingDirectory></Exec></Actions></Task>"#,
        escape(&executable.to_string_lossy()),
        escape(&format!(
            "--startup --data-dir {}",
            quoted_argument(&data.to_string_lossy())
        )),
        escape(&executable.parent().unwrap().to_string_lossy())
    )
}

pub(crate) fn encoded(xml: &str) -> Vec<u8> {
    [0xff, 0xfe]
        .into_iter()
        .chain(xml.encode_utf16().flat_map(u16::to_le_bytes))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn task_file_has_consistent_utf16_bom_declaration_and_unicode_arguments() {
        let xml = document(
            Path::new(r"D:\程序 & 测试\InterestingMouse-Rust.exe"),
            Path::new(r"D:\我的设置"),
            "S-1-5-21-123-1001",
        );
        let bytes = encoded(&xml);
        assert_eq!(&bytes[..2], &[0xff, 0xfe]);
        let decoded = String::from_utf16(
            &bytes[2..]
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert_eq!(decoded, xml);
        assert!(decoded.starts_with("<?xml version=\"1.0\" encoding=\"UTF-16\"?>"));
        assert!(decoded.contains(r"D:\程序 &amp; 测试\InterestingMouse-Rust.exe"));
        assert!(decoded.contains(r"--startup --data-dir &quot;D:\我的设置&quot;"));
        assert!(decoded.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(decoded.contains("<Priority>5</Priority>"));
    }

    #[test]
    #[ignore = "read-only check against a local Task Scheduler task"]
    fn task_enabled_flag_matches_scheduler() {
        let _com = crate::runtime::ComApartment::new();
        let name = std::env::var("IM_TEST_TASK_NAME").unwrap();
        let expected = std::env::var("IM_TEST_TASK_ENABLED")
            .unwrap()
            .parse::<bool>()
            .unwrap();
        assert_eq!(state(&name).unwrap(), Some(expected));
        let missing = format!("InterestingMouse-Test-Missing-{}", std::process::id());
        assert_eq!(state(&missing).unwrap(), None);
    }

    #[test]
    fn task_arguments_round_trip_through_windows_parser() {
        use windows::{
            core::PCWSTR,
            Win32::{
                Foundation::{LocalFree, HLOCAL},
                UI::Shell::CommandLineToArgvW,
            },
        };
        for raw in [
            r"config",
            r"config\",
            r".\my settings\",
            r"D:\",
            r"D:\my settings\",
            r"D:\中文 & 记录\\",
            r"\\server\share\profile\",
            r"D:\a &amp; b\",
        ] {
            let data = std::path::absolute(raw).unwrap();
            let xml = document(
                Path::new(r"D:\app\InterestingMouse-Lite.exe"),
                &data,
                "S-1-5-21-1",
            );
            let args = xml
                .split_once("<Arguments>")
                .unwrap()
                .1
                .split_once("</Arguments>")
                .unwrap()
                .0
                .replace("&quot;", "\"")
                .replace("&amp;", "&");
            let command = crate::platform::wide(&format!("app.exe {args}"));
            let mut count = 0;
            let parsed = unsafe {
                let p = CommandLineToArgvW(PCWSTR(command.as_ptr()), &mut count);
                assert!(!p.is_null());
                let values = std::slice::from_raw_parts(p, count as usize)
                    .iter()
                    .map(|v| v.to_string().unwrap())
                    .collect::<Vec<_>>();
                let _ = LocalFree(Some(HLOCAL(p.cast())));
                values
            };
            assert_eq!(
                parsed,
                ["app.exe", "--startup", "--data-dir", data.to_str().unwrap()],
                "{raw}"
            );
        }
    }
}
