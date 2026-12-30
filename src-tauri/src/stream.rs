//! Splits the Stats API byte stream into messages. Rocket League sends JSON
//! objects back to back over plain TCP with no delimiter, and usually ships
//! `Data` as a JSON string inside the JSON.
//!
//! Framing approach adapted from rl-stats-overlay (MIT, see NOTICES.md).

use serde_json::Value;

/// A message this large means we lost our place in the stream.
const MAX_BUFFER: usize = 4 * 1024 * 1024;

#[derive(Default)]
pub struct Framer {
    buf: Vec<u8>,
}

impl Framer {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<(String, Value)> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        let mut pos = 0;
        while let Some(start) = self.buf[pos..].iter().position(|&b| b == b'{').map(|i| pos + i) {
            let mut items = serde_json::Deserializer::from_slice(&self.buf[start..]).into_iter::<Value>();
            match items.next() {
                Some(Ok(message)) => {
                    pos = start + items.byte_offset();
                    out.extend(decode(message));
                }
                Some(Err(e)) if e.is_eof() => {
                    pos = start;
                    break;
                }
                // Garbage: resume at the next object.
                _ => pos = start + 1,
            }
        }
        self.buf.drain(..pos);
        if self.buf.len() > MAX_BUFFER {
            self.buf.clear();
        }
        out
    }
}

fn decode(mut message: Value) -> Option<(String, Value)> {
    let event = message.get("Event")?.as_str()?.to_owned();
    let data = match message.get_mut("Data").map(Value::take) {
        Some(Value::String(s)) => serde_json::from_str(&s).ok()?,
        Some(v) => v,
        None => Value::Null,
    };
    Some((event, data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn splits_messages_at_any_byte_boundary() {
        let bytes = "{\"Event\":\"A\",\"Data\":{\"Name\":\"Zoë }{\"}}\r\n{\"Event\":\"B\",\"Data\":\"{\\\"x\\\":1}\"}".as_bytes();
        for cut in 0..bytes.len() {
            let mut f = Framer::default();
            let mut got = f.push(&bytes[..cut]);
            got.extend(f.push(&bytes[cut..]));
            assert_eq!(got, [("A".into(), json!({"Name": "Zoë }{"})), ("B".into(), json!({"x": 1}))]);
        }
    }

    #[test]
    fn recovers_after_garbage() {
        let got = Framer::default().push(b"{oops} {\"Event\":\"A\",\"Data\":{}}");
        assert_eq!(got.len(), 1);
    }
}
