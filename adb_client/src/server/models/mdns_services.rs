use regex::bytes::Regex;
use std::net::SocketAddrV4;
use std::sync::LazyLock;
use std::{fmt::Display, str::FromStr};

use crate::RustADBError;

static MDNS_SERVICES_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new("^([^\t]+)\t([^\t]+)\t([\\d\\.]+:\\d+)\n?$")
        .expect("Cannot build mdns services regex")
});

/// Represents MDNS Services
#[derive(Debug, Clone)]
pub struct MDNSServices {
    /// Service name
    pub service_name: String,
    /// Reg type
    pub reg_type: String,
    /// IP addr with port
    pub socket_v4: SocketAddrV4,
}

impl Display for MDNSServices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}\t{}\t{}",
            self.service_name, self.reg_type, self.socket_v4
        )
    }
}

impl TryFrom<&[u8]> for MDNSServices {
    type Error = RustADBError;

    fn try_from(value: &[u8]) -> Result<Self, Self::Error> {
        let groups = MDNS_SERVICES_REGEX
            .captures(value)
            .ok_or(RustADBError::RegexParsingError)?;
        Ok(Self {
            service_name: String::from_utf8(
                groups
                    .get(1)
                    .ok_or(RustADBError::RegexParsingError)?
                    .as_bytes()
                    .to_vec(),
            )?,
            reg_type: String::from_utf8(
                groups
                    .get(2)
                    .ok_or(RustADBError::RegexParsingError)?
                    .as_bytes()
                    .to_vec(),
            )?,
            socket_v4: SocketAddrV4::from_str(&String::from_utf8(
                groups
                    .get(3)
                    .ok_or(RustADBError::RegexParsingError)?
                    .as_bytes()
                    .to_vec(),
            )?)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, SocketAddrV4};

    use crate::server::MDNSServices;

    #[test]
    fn test_mdns_services_parsing() {
        let inputs = [
            (
                "adb-DEVICE-DEV\t_adb-tls-connect._tcp\t192.168.1.42:37123",
                "adb-DEVICE-DEV",
                "_adb-tls-connect._tcp",
                SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 42), 37123),
            ),
            (
                "adb-DEVICE-DEV (2)\t_adb-tls-pairing._tcp\t10.0.0.7:40001\n",
                "adb-DEVICE-DEV (2)",
                "_adb-tls-pairing._tcp",
                SocketAddrV4::new(Ipv4Addr::new(10, 0, 0, 7), 40001),
            ),
        ];

        for (input, service_name, reg_type, socket_v4) in inputs {
            let service = MDNSServices::try_from(input.as_bytes())
                .unwrap_or_else(|e| panic!("cannot parse {input:?}: {e}"));
            assert_eq!(service.service_name, service_name);
            assert_eq!(service.reg_type, reg_type);
            assert_eq!(service.socket_v4, socket_v4);
        }
    }

    #[test]
    fn test_mdns_services_parsing_invalid() {
        let inputs = [
            "",
            "adb-DEVICE-DEV _adb-tls-connect._tcp 192.168.1.42:37123",
            "adb-DEVICE-DEV\t_adb-tls-connect._tcp",
            "\t_adb-tls-connect._tcp\t192.168.1.42:37123",
        ];

        for input in inputs {
            assert!(
                MDNSServices::try_from(input.as_bytes()).is_err(),
                "{input:?} should not be parsed"
            );
        }
    }
}
