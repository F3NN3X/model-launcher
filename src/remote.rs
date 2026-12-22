//! Servers that this app does not run itself, such as Ollama, LM Studio or one on
//! another computer. A preset can point at a model there, and apps then reach it
//! at the usual address and under the usual name.

use std::{
    io::Read as _,
    net::{SocketAddr, TcpStream, ToSocketAddrs as _},
    time::Duration,
};

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::Value;

/// Programs that serve models at an address of their own on this computer.
const USUAL: [(&str, u16); 2] = [("Ollama", 11434), ("LM Studio", 1234)];
const PATIENCE: Duration = Duration::from_secs(5);
/// More than any list of models needs.
const LONGEST_LIST: u64 = 4 << 20;

/// Where a model is.
#[derive(Clone, PartialEq)]
pub struct Remote {
    pub host: String,
    pub port: u16,
    /// What it is called there.
    pub model: String,
    pub key: Option<String>,
}

/// Without the key, which has no place in a log.
impl std::fmt::Debug for Remote {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} at {}:{}", self.model, self.host, self.port)
    }
}

/// The host and port in an address such as `http://192.168.1.5:11434/v1`.
pub fn parse(address: &str) -> Result<(String, u16)> {
    let address = address.trim();
    ensure!(
        !address.to_ascii_lowercase().starts_with("https:"),
        "Only http addresses work, for servers on this computer or in your network"
    );
    let bare = address.strip_prefix("http://").unwrap_or(address);
    let (place, path) = bare.split_once('/').unwrap_or((bare, ""));
    ensure!(
        matches!(path.trim_end_matches('/'), "" | "v1"),
        "Give the address up to the port, such as http://192.168.1.5:11434"
    );
    let (host, port) = match place.rsplit_once(':') {
        Some((host, port)) if !host.ends_with(':') => {
            let port = port.parse().ok().filter(|port| *port > 0);
            (host, port.context("The port is not a number")?)
        }
        _ => (place, 80),
    };
    let is_plain = |c: char| c.is_ascii_alphanumeric() || ".-[]:_".contains(c);
    ensure!(
        !host.is_empty() && host.chars().all(is_plain),
        "The address has no name or number of a computer"
    );
    Ok((host.into(), port))
}

/// Written the same way however it was typed.
pub fn address(host: &str, port: u16) -> String {
    format!("http://{host}:{port}")
}

/// Whether it is this computer.
pub fn is_here(host: &str) -> bool {
    matches!(
        host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "[::1]" | "0.0.0.0"
    )
}

/// A connection to it; names can stand for several addresses.
pub fn connect(host: &str, port: u16, patience: Duration) -> std::io::Result<TcpStream> {
    let host = host.trim_matches(['[', ']']);
    let mut last = std::io::ErrorKind::NotFound.into();
    let addresses: Vec<SocketAddr> = (host, port).to_socket_addrs()?.collect();
    for address in addresses {
        match TcpStream::connect_timeout(&address, patience) {
            Ok(stream) => return Ok(stream),
            Err(err) => last = err,
        }
    }
    Err(last)
}

/// The models that the server at `address` has.
pub fn models(address: &str, key: Option<&str>) -> Result<Vec<String>> {
    // Not to be led elsewhere, as the key would go along.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(PATIENCE))
        .max_redirects(0)
        .build()
        .into();
    let mut request = agent.get(format!("{address}/v1/models"));
    if let Some(key) = key {
        request = request.header("Authorization", format!("Bearer {key}"));
    }
    let answer = match request.call() {
        Ok(answer) => answer,
        Err(ureq::Error::StatusCode(401 | 403)) if key.is_some() => {
            bail!("{address} does not take the key")
        }
        Err(ureq::Error::StatusCode(401 | 403)) => bail!("{address} asks for a key"),
        Err(ureq::Error::StatusCode(code)) => bail!("{address} answered with status {code}"),
        Err(_) => bail!("{address} does not answer"),
    };
    let mut text = String::new();
    answer
        .into_body()
        .into_reader()
        .take(LONGEST_LIST)
        .read_to_string(&mut text)
        .with_context(|| format!("read the answer of {address}"))?;
    read_models(&text).with_context(|| format!("{address} is not a server for models"))
}

fn read_models(json: &str) -> Option<Vec<String>> {
    let list: Value = serde_json::from_str(json).ok()?;
    let list = list["data"].as_array()?;
    let ids = list.iter().filter_map(|model| model["id"].as_str());
    Some(ids.map(str::to_string).collect())
}

/// A server that was found, by what it probably is.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub address: String,
    pub models: Vec<String>,
}

/// The well-known ones that run on this computer now.
pub fn look() -> Vec<Found> {
    USUAL
        .into_iter()
        .filter_map(|(name, port)| {
            let address = address("127.0.0.1", port);
            let models = models(&address, None).ok()?;
            Some(Found {
                name: name.into(),
                address,
                models,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_read_as_people_write_them() {
        let read = |text: &str| parse(text).ok();
        let pc = Some(("192.168.1.5".to_string(), 11434));
        assert_eq!(read("http://192.168.1.5:11434/v1/"), pc);
        assert_eq!(read(" 192.168.1.5:11434 "), pc);
        assert_eq!(read("http://my-pc"), Some(("my-pc".into(), 80)));
        assert_eq!(read("[::1]:8080"), Some(("[::1]".into(), 8080)));
        for bad in [
            "",
            "https://a:1",
            "http://a:1/api",
            "a:x",
            "a:0",
            "user@a:1",
            "a\r\nb:1",
        ] {
            assert_eq!(read(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_models_there_are_read_and_the_key_is_not_shown() {
        let json = r#"{"object":"list","data":[{"id":"llama3:8b"},{"x":1},{"id":"b"}]}"#;
        assert_eq!(read_models(json).unwrap(), ["llama3:8b", "b"]);
        assert_eq!(read_models("<html>"), None);
        let remote = Remote {
            host: "a".into(),
            port: 1,
            model: "m".into(),
            key: Some("secret".into()),
        };
        assert_eq!(format!("{remote:?}"), "m at a:1");
    }
}
