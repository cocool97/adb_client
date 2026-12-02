use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, Instant};

const COMPLETE: &str = "__ADB_CLI_PACKAGES_COMPLETE__";
const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy)]
enum ShellProtocol {
    V1,
    V2,
}

struct ShellReply<'a> {
    stdout: &'a str,
    stderr: &'a str,
}

fn accept(listener: &TcpListener) -> TcpStream {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(TIMEOUT)).unwrap();
                stream.set_write_timeout(Some(TIMEOUT)).unwrap();
                return stream;
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("expected a connection from adb_cli: {error}"),
        }
    }
}

fn expect_request(stream: &mut TcpStream, expected: &str) {
    let mut length = [0; 4];
    stream.read_exact(&mut length).unwrap();
    let length = usize::from_str_radix(std::str::from_utf8(&length).unwrap(), 16).unwrap();
    let mut request = vec![0; length];
    stream.read_exact(&mut request).unwrap();
    assert_eq!(std::str::from_utf8(&request).unwrap(), expected);
    stream.write_all(b"OKAY").unwrap();
}

fn write_shell_packet(stream: &mut TcpStream, channel: u8, payload: &[u8]) {
    stream.write_all(&[channel]).unwrap();
    let length = u32::try_from(payload.len()).unwrap();
    stream.write_all(&length.to_le_bytes()).unwrap();
    stream.write_all(payload).unwrap();
}

fn run_packages(
    user: Option<i32>,
    protocol: ShellProtocol,
    replies: [ShellReply<'_>; 2],
) -> Output {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap().to_string();
    listener.set_nonblocking(true).unwrap();

    thread::scope(|scope| {
        let server = scope.spawn(move || {
            // The CLI first probes for a running local ADB server without sending a request.
            drop(accept(&listener));

            let mut features = accept(&listener);
            expect_request(&mut features, "host:transport-any");
            expect_request(&mut features, "host:features");
            let payload: &[u8] = match protocol {
                ShellProtocol::V1 => b"0000",
                ShellProtocol::V2 => b"0008shell_v2",
            };
            features.write_all(payload).unwrap();
            drop(features);

            let user = user.unwrap_or(0);
            let shell_service = match protocol {
                ShellProtocol::V1 => "shell",
                ShellProtocol::V2 => "shell,v2,raw",
            };
            for (filter, reply) in ["-s", "-3"].into_iter().zip(replies) {
                let mut stream = accept(&listener);
                expect_request(&mut stream, "host:transport-any");
                expect_request(
                    &mut stream,
                    &format!(
                        "{shell_service}:pm list packages {filter} --user {user} && echo {COMPLETE}"
                    ),
                );
                match protocol {
                    ShellProtocol::V1 => stream.write_all(reply.stdout.as_bytes()).unwrap(),
                    ShellProtocol::V2 => {
                        write_shell_packet(&mut stream, 1, reply.stdout.as_bytes());
                        write_shell_packet(&mut stream, 2, reply.stderr.as_bytes());
                        write_shell_packet(&mut stream, 3, &[0]);
                    }
                }
            }
        });

        let mut command = Command::new(env!("CARGO_BIN_EXE_adb_cli"));
        command
            .args(["local", "-a", &address, "packages"])
            .env_remove("TERM")
            .env_remove("RUST_LOG");
        if let Some(user) = user {
            command.args(["--user", &user.to_string()]);
        }
        let output = command.output().unwrap();
        server.join().unwrap();
        output
    })
}

#[test]
fn lists_sorted_package_groups_for_the_selected_user() {
    for (user, protocol, user_packages) in [
        (
            None,
            ShellProtocol::V2,
            ["com.example.player", "com.example.maps"],
        ),
        (
            Some(10),
            ShellProtocol::V1,
            ["com.work.tasks", "com.work.mail"],
        ),
    ] {
        let [last, first] = user_packages;
        let system = format!("package:com.android.settings\r\npackage:android\r\n{COMPLETE}\r\n");
        let installed = format!("package:{last}\npackage:{first}\n{COMPLETE}\n");
        let output = run_packages(
            user,
            protocol,
            [
                ShellReply {
                    stdout: &system,
                    stderr: "",
                },
                ShellReply {
                    stdout: &installed,
                    stderr: "",
                },
            ],
        );

        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!(
                "System packages\nandroid\ncom.android.settings\n\nUser-installed packages\n{first}\n{last}\n"
            ),
        );
    }
}

#[test]
fn lists_a_user_with_no_user_installed_packages() {
    let system = format!("package:android\n{COMPLETE}\n");
    let installed = format!("{COMPLETE}\n");
    let output = run_packages(
        Some(11),
        ShellProtocol::V2,
        [
            ShellReply {
                stdout: &system,
                stderr: "",
            },
            ShellReply {
                stdout: &installed,
                stderr: "",
            },
        ],
    );

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.stdout,
        b"System packages\nandroid\n\nUser-installed packages\n"
    );
}

#[test]
fn rejects_invalid_android_user_ids_before_connecting() {
    for user in ["-1", "2147483648", "work"] {
        let output = Command::new(env!("CARGO_BIN_EXE_adb_cli"))
            .args(["local", "-a", "127.0.0.1:0", "packages"])
            .arg(format!("--user={user}"))
            .env("PATH", "")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(output.stdout.as_slice(), b"");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("--user") && stderr.contains(user),
            "{stderr}"
        );
    }
}

#[test]
fn reports_denied_package_queries_without_printing_partial_results() {
    let permission_error =
        "Error: java.lang.SecurityException: Shell does not have permission to access user 150";
    let system = format!("package:android\n{COMPLETE}\n");
    let complete = format!("{COMPLETE}\n");
    let merged_output = format!("{permission_error}\n{COMPLETE}\n");
    for (protocol, denied) in [
        (
            ShellProtocol::V1,
            ShellReply {
                stdout: &merged_output,
                stderr: "",
            },
        ),
        (
            ShellProtocol::V2,
            ShellReply {
                stdout: &complete,
                stderr: permission_error,
            },
        ),
    ] {
        let output = run_packages(
            Some(150),
            protocol,
            [
                ShellReply {
                    stdout: &system,
                    stderr: "",
                },
                denied,
            ],
        );
        assert!(!output.status.success());
        assert_eq!(output.stdout.as_slice(), b"");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(permission_error), "{stderr}");
    }
}

#[test]
fn rejects_a_disconnected_shell_without_printing_partial_results() {
    let system = format!("package:android\n{COMPLETE}\n");
    let output = run_packages(
        None,
        ShellProtocol::V1,
        [
            ShellReply {
                stdout: &system,
                stderr: "",
            },
            ShellReply {
                stdout: "package:com.example.maps\n",
                stderr: "",
            },
        ],
    );

    assert!(!output.status.success());
    assert_eq!(output.stdout.as_slice(), b"");
}
