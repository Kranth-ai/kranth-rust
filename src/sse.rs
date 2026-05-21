//! SSE stream helper — parses `data:` frames into [`SimEvent`].

use async_stream::try_stream;
use futures::Stream;
use futures::StreamExt;

use crate::client::Kranth;
use crate::errors::{Error, Result};
use crate::types::SimEvent;

pub(crate) fn stream_sim_events(
    client: Kranth,
    sim_id: String,
) -> impl Stream<Item = Result<SimEvent>> {
    try_stream! {
        let url = format!("{}/v1/sims/{}/events", client.base_url(), sim_id);
        let resp = client
            .http()
            .get(url)
            .bearer_auth(client.api_key())
            .header("accept", "text/event-stream")
            .send()
            .await?;
        let status = resp.status();
        let mut stream = if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(Error::Api {
                status: status.as_u16(),
                code: "stream_open_failed".into(),
                message: body,
            })?;
        } else {
            resp.bytes_stream()
        };
        let mut buf: Vec<u8> = Vec::with_capacity(8 * 1024);
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            buf.extend_from_slice(&chunk);
            // Frames end on a blank line (\n\n or \r\n\r\n).
            while let Some(pos) = find_frame_end(&buf) {
                let frame = buf[..pos].to_vec();
                let drop_n = pos + delim_len(&buf[pos..]);
                buf.drain(..drop_n);
                let payload = extract_data_lines(&frame);
                if payload.is_empty() || payload == "ping" {
                    continue;
                }
                match serde_json::from_str::<SimEvent>(&payload) {
                    Ok(ev) => yield ev,
                    Err(_) => { /* skip non-JSON keep-alives */ }
                }
            }
        }
    }
}

fn find_frame_end(buf: &[u8]) -> Option<usize> {
    // Look for "\n\n" or "\r\n\r\n" — return start index of the delimiter.
    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
        return Some(i);
    }
    buf.windows(2).position(|w| w == b"\n\n")
}

fn delim_len(after_start: &[u8]) -> usize {
    if after_start.starts_with(b"\r\n\r\n") {
        4
    } else {
        2
    }
}

fn extract_data_lines(frame: &[u8]) -> String {
    let text = std::str::from_utf8(frame).unwrap_or_default();
    let mut out = String::new();
    for line in text.split('\n') {
        let line = line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("data:") {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(rest.trim_start());
        }
    }
    out
}
