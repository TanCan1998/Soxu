//! 有界回环模型目录探测，不传认证头、不跟随重定向。
use crate::GatewayProbeTarget;
use serde_json::Value;
use soxu_core::{ModelDescriptor, ThinkingEffort};
use std::{
    collections::HashSet,
    io::{self, BufRead, BufReader, Read, Write},
    net::TcpStream,
    time::{Duration, Instant},
};

const LIMIT: usize = 2 * 1024 * 1024;
const MAX_MODELS: usize = 256;
const MAX_FIELD_BYTES: usize = 256;
const HEAD_LIMIT: usize = 16 * 1024;
const TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Debug, Default)]
pub struct ModelProbe {
    pub latency_ms: Option<u64>,
    pub models: Option<Vec<ModelDescriptor>>,
}

/// 仅访问已经归一化的数字回环地址；失败及空目录均交由宿主回退。
pub fn probe_models(target: GatewayProbeTarget) -> ModelProbe {
    let start = Instant::now();
    let deadline = start + TIMEOUT;
    let connect_deadline = start + Duration::from_millis(250);
    if !target.primary.ip().is_loopback() || target.fallback.is_some_and(|a| !a.ip().is_loopback())
    {
        return ModelProbe::default();
    }
    for (index, address) in std::iter::once(target.primary)
        .chain(target.fallback)
        .enumerate()
    {
        let Some(remaining) = connect_deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
        else {
            break;
        };
        let budget = if index == 0 && target.fallback.is_some() {
            remaining / 2
        } else {
            remaining
        };
        let Ok(mut stream) = TcpStream::connect_timeout(&address, budget) else {
            continue;
        };
        let latency_ms = u64::try_from(start.elapsed().as_millis()).ok();
        let models = (|| {
            stream
                .set_write_timeout(Some(deadline.checked_duration_since(Instant::now())?))
                .ok()?;
            write!(stream, "GET /v1/models HTTP/1.1\r\nHost: {address}\r\nAccept: application/json\r\nConnection: close\r\n\r\n").ok()?;
            let mut reader = BufReader::new(DeadlineReader {
                stream,
                deadline,
                remaining: LIMIT + HEAD_LIMIT,
            });
            parse_models(&read_body(&mut reader)?)
        })();
        return ModelProbe { latency_ms, models };
    }
    ModelProbe::default()
}

struct DeadlineReader {
    stream: TcpStream,
    deadline: Instant,
    remaining: usize,
}

impl Read for DeadlineReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let timeout = self
            .deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or(io::ErrorKind::TimedOut)?;
        if self.remaining == 0 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.stream.set_read_timeout(Some(timeout))?;
        let len = buf.len().min(self.remaining);
        let read = self.stream.read(&mut buf[..len])?;
        self.remaining -= read;
        Ok(read)
    }
}

fn line(reader: &mut impl BufRead, remaining: &mut usize) -> Option<String> {
    let mut bytes = Vec::new();
    let n = reader
        .take(*remaining as u64)
        .read_until(b'\n', &mut bytes)
        .ok()?;
    *remaining -= n;
    let text = std::str::from_utf8(&bytes).ok()?.strip_suffix("\r\n")?;
    Some(text.to_owned())
}

fn read_body(reader: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut budget = HEAD_LIMIT;
    let status = line(reader, &mut budget)?;
    if !matches!(
        status.split_whitespace().next(),
        Some("HTTP/1.0" | "HTTP/1.1")
    ) || status.split_whitespace().nth(1) != Some("200")
    {
        return None;
    }
    let mut length = None;
    let mut chunked = false;
    loop {
        let header = line(reader, &mut budget)?;
        if header.is_empty() {
            break;
        }
        let (name, value) = header.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            if length.is_some() {
                return None;
            }
            length = Some(value.trim().parse::<usize>().ok()?);
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            if chunked || !value.trim().eq_ignore_ascii_case("chunked") {
                return None;
            }
            chunked = true;
        }
    }
    let mut body = Vec::new();
    if chunked {
        if length.is_some() {
            return None;
        }
        loop {
            let size = line(reader, &mut budget)?;
            let size = usize::from_str_radix(size.split(';').next()?, 16).ok()?;
            if size == 0 {
                while !line(reader, &mut budget)?.is_empty() {}
                break;
            }
            let end = body.len().checked_add(size).filter(|n| *n <= LIMIT)?;
            let start = body.len();
            body.resize(end, 0);
            reader.read_exact(&mut body[start..]).ok()?;
            let mut separator = [0; 2];
            reader.read_exact(&mut separator).ok()?;
            if separator != *b"\r\n" {
                return None;
            }
        }
    } else if let Some(length) = length {
        if length > LIMIT {
            return None;
        }
        body.resize(length, 0);
        reader.read_exact(&mut body).ok()?;
    } else {
        reader
            .take((LIMIT + 1) as u64)
            .read_to_end(&mut body)
            .ok()?;
        if body.len() > LIMIT {
            return None;
        }
    }
    Some(body)
}

fn parse_models(body: &[u8]) -> Option<Vec<ModelDescriptor>> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let mut seen = HashSet::new();
    let models: Vec<_> = value
        .get("data")?
        .as_array()?
        .iter()
        .filter_map(|model| {
            let id = model["id"].as_str()?.trim();
            if id.is_empty()
                || id.len() > MAX_FIELD_BYTES
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_./:[]".contains(&b))
                || id.starts_with('-')
                || !seen.insert(id)
            {
                return None;
            }
            let display = |key: &str| {
                model[key].as_str().map(str::trim).filter(|s| {
                    !s.is_empty() && s.len() <= MAX_FIELD_BYTES && !s.chars().any(char::is_control)
                })
            };
            let levels = &model["reasoning_levels"];
            let mut options = Vec::new();
            if model["reasoning"] != false {
                for (name, effort) in [
                    ("low", ThinkingEffort::Low),
                    ("medium", ThinkingEffort::Medium),
                    ("high", ThinkingEffort::High),
                    ("xhigh", ThinkingEffort::Xhigh),
                    ("max", ThinkingEffort::Max),
                ] {
                    if levels
                        .as_array()
                        .is_some_and(|a| a.iter().any(|v| v.as_str() == Some(name)))
                    {
                        options.push(effort);
                    }
                }
                if options.is_empty() && model["reasoning"] == true && levels.is_null() {
                    options.push(ThinkingEffort::Medium);
                }
            }
            Some(ModelDescriptor {
                model_id: id.to_owned(),
                display_name: display("display_name").unwrap_or(id).to_owned(),
                tier: display("owned_by").unwrap_or("Magpie").to_owned(),
                note: "协同路由".to_owned(),
                context_window_limit: model["context_window"].as_u64().unwrap_or_default(),
                thinking_options: options,
                native_direct_only_agent: None,
            })
        })
        .take(MAX_MODELS)
        .collect();
    (!models.is_empty()).then_some(models)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oversized_catalog_is_capped_and_invalid_json_rejected() {
        let mut data = vec![serde_json::json!({"id":"x".repeat(MAX_FIELD_BYTES + 1)})];
        data.extend((0..MAX_MODELS + 8).map(|i| serde_json::json!({"id":format!("group/fixture-{i}"),"display_name":"z".repeat(MAX_FIELD_BYTES + 1)})));
        let models =
            parse_models(&serde_json::to_vec(&serde_json::json!({"data":data})).expect("夹具"))
                .expect("有效目录");
        assert_eq!(models.len(), MAX_MODELS);
        assert_eq!(models[0].display_name, "group/fixture-0");
        assert_eq!(
            models[MAX_MODELS - 1].model_id,
            format!("group/fixture-{}", MAX_MODELS - 1)
        );
        assert!(parse_models(b"{broken").is_none());
    }

    #[test]
    fn stalled_http_response_falls_back_within_probe_budget() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("回环夹具");
        let address = listener.local_addr().expect("地址");
        let (stop, wait) = std::sync::mpsc::channel::<()>();
        let worker = std::thread::spawn(move || {
            let (_socket, _) = listener.accept().expect("连接");
            let _ = wait.recv_timeout(Duration::from_secs(3));
        });
        let start = Instant::now();
        let result = probe_models(GatewayProbeTarget {
            primary: address,
            fallback: None,
        });
        let elapsed = start.elapsed();
        let _ = stop.send(());
        worker.join().expect("回收探针夹具");
        assert!(result.latency_ms.is_some());
        assert!(result.models.is_none());
        assert!(
            elapsed < Duration::from_secs(3),
            "探针应先于夹具自然结束超时"
        );
    }

    #[test]
    fn decodes_framing_and_model_fields() {
        let json = br#"{"data":[{"id":"group/test","display_name":"Test","owned_by":"fixture","context_window":123,"reasoning":true,"reasoning_levels":["max","low","high","unknown"]},{"id":"group/test"},{"id":"plain"}]}"#;
        for body in [
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{}",
                json.len(),
                String::from_utf8_lossy(json)
            ),
            format!(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
                json.len(),
                String::from_utf8_lossy(json)
            ),
            format!("HTTP/1.1 200 OK\r\n\r\n{}", String::from_utf8_lossy(json)),
        ] {
            let models =
                parse_models(&read_body(&mut body.as_bytes()).expect("HTTP body")).expect("models");
            assert_eq!(models.len(), 2);
            assert_eq!(models[0].context_window_limit, 123);
            assert_eq!(
                models[0].thinking_options,
                [
                    ThinkingEffort::Low,
                    ThinkingEffort::High,
                    ThinkingEffort::Max
                ]
            );
            assert_eq!(models[1].display_name, "plain");
        }
        assert!(
            read_body(&mut b"HTTP/1.1 200 OK\r\nContent-Length: 2097153\r\n\r\n".as_slice())
                .is_none()
        );
        assert!(read_body(&mut b"HTTP/1.1 302 Found\r\n\r\n".as_slice()).is_none());
        assert!(parse_models(b"{\"data\":[]}").is_none());
    }
}
