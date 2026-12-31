use sea_orm::prelude::IpNetwork;
use serde::{Deserialize, Deserializer, Serializer};
use std::net::IpAddr;
use std::str::FromStr;

pub fn serialize<S>(value: &IpNetwork, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    serializer.serialize_str(&value.ip().to_string())
}

pub fn deserialize<'de, D>(deserializer: D) -> Result<IpNetwork, D::Error>
where
    D: Deserializer<'de>,
{
    let text = String::deserialize(deserializer)?;
    if let Ok(ip) = IpAddr::from_str(&text) {
        return Ok(IpNetwork::from(ip));
    }
    IpNetwork::from_str(&text).map_err(serde::de::Error::custom)
}

#[cfg(test)]
mod tests {
    use sea_orm::prelude::IpNetwork;
    use serde::{Deserialize, Serialize};

    #[derive(Serialize, Deserialize, Debug, PartialEq)]
    struct IpWrap {
        #[serde(with = "super")]
        ip_address: IpNetwork,
    }

    fn wrap(address: &str) -> IpWrap {
        IpWrap {
            ip_address: address.parse().expect("parse address"),
        }
    }

    #[test]
    fn addresses_serialize_without_a_prefix_length() {
        for (address, expected) in [
            ("127.0.0.10", r#"{"ip_address":"127.0.0.10"}"#),
            ("127.0.0.10/24", r#"{"ip_address":"127.0.0.10"}"#),
            ("2001:db8::1", r#"{"ip_address":"2001:db8::1"}"#),
        ] {
            let json = serde_json::to_string(&wrap(address)).expect("serialize");
            assert_eq!(json, expected);
        }
    }

    #[test]
    fn plain_and_cidr_addresses_deserialize() {
        for (json, expected) in [
            (r#"{"ip_address":"127.0.0.10"}"#, "127.0.0.10/32"),
            (r#"{"ip_address":"127.0.0.10/32"}"#, "127.0.0.10/32"),
            (r#"{"ip_address":"10.0.0.0/8"}"#, "10.0.0.0/8"),
            (r#"{"ip_address":"2001:db8::1"}"#, "2001:db8::1/128"),
        ] {
            assert_eq!(
                serde_json::from_str::<IpWrap>(json).expect("deserialize"),
                wrap(expected),
            );
        }
    }

    #[test]
    fn malformed_addresses_are_rejected() {
        for json in [
            r#"{"ip_address":"not-an-address"}"#,
            r#"{"ip_address":"127.0.0.1/33"}"#,
            r#"{"ip_address":""}"#,
            r#"{"ip_address":2130706433}"#,
        ] {
            assert!(serde_json::from_str::<IpWrap>(json).is_err(), "{json}");
        }
    }
}
