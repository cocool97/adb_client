use std::io::{Write, stdout};

use adb_client::ADBDeviceExt;

use crate::models::{ADBCliError, ADBCliResult};

const PACKAGES_COMPLETE: &str = "__ADB_CLI_PACKAGES_COMPLETE__";

pub fn handle_packages_command(device: &dyn ADBDeviceExt, user: i32) -> ADBCliResult<()> {
    let system_packages = list_packages(device, user, "-s", "system")?;
    let user_packages = list_packages(device, user, "-3", "user-installed")?;

    let mut output = stdout().lock();
    writeln!(output, "System packages")?;
    for package in system_packages {
        writeln!(output, "{package}")?;
    }
    writeln!(output, "\nUser-installed packages")?;
    for package in user_packages {
        writeln!(output, "{package}")?;
    }
    Ok(())
}

fn list_packages(
    device: &dyn ADBDeviceExt,
    user: i32,
    filter: &str,
    kind: &str,
) -> ADBCliResult<Vec<String>> {
    let list_error = |detail: &str| {
        ADBCliError::Standard(
            format!("could not list {kind} packages for Android user {user}: {detail}").into(),
        )
    };

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    // Legacy shells merge stdout and stderr and do not report the command's exit status.
    let status = device.shell_command(
        &format!("pm list packages {filter} --user {user} && echo {PACKAGES_COMPLETE}"),
        Some(&mut stdout),
        Some(&mut stderr),
    )?;

    // Some Android versions report inaccessible users on stderr and still exit successfully.
    let stderr = String::from_utf8_lossy(&stderr);
    if !stderr.trim().is_empty() {
        return Err(list_error(stderr.trim()));
    }

    let stdout = String::from_utf8_lossy(&stdout);
    let mut lines = stdout.trim_end().lines();
    let completed = lines.next_back() == Some(PACKAGES_COMPLETE);
    let lines = if completed { lines } else { stdout.lines() };
    let mut packages = Vec::new();
    for line in lines.map(str::trim).filter(|line| !line.is_empty()) {
        let package = line
            .strip_prefix("package:")
            .filter(|package| !package.is_empty() && !package.contains(char::is_whitespace))
            .ok_or_else(|| list_error(line))?;
        packages.push(package.to_owned());
    }

    if let Some(status @ 1..) = status {
        return Err(list_error(&format!("shell exited with status {status}")));
    }
    if !completed {
        return Err(list_error("package manager did not report success"));
    }

    packages.sort_unstable();
    Ok(packages)
}
