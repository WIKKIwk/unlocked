//! Shared helpers for NTP (Beijing wall clock) and device id generation.

use anyhow::{anyhow, Context, Result};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use chrono_tz::Asia::Shanghai;
use chrono_tz::Tz;
use rand::Rng;
use sha1::{Digest, Sha1};
use std::net::{ToSocketAddrs, UdpSocket};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const NTP_UNIX_OFFSET: u64 = 2_208_988_800;

pub type BeijingDateTime = DateTime<Tz>;

/// SNTP client — returns UTC `DateTime` from server transmit time.
pub fn ntp_utc(server: &str) -> Result<DateTime<Utc>> {
    let server_addr = (server, 123)
        .to_socket_addrs()
        .context("resolve NTP server")?
        .next()
        .ok_or_else(|| anyhow!("no address for NTP server"))?;

    let socket = UdpSocket::bind("0.0.0.0:0").context("bind UDP for NTP")?;
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .context("NTP read timeout")?;

    let mut pkt = [0u8; 48];
    pkt[0] = 0x1b; // LI=0, VN=3, mode=3 (client)

    socket
        .send_to(&pkt, server_addr)
        .with_context(|| format!("send NTP to {server}"))?;

    let mut buf = [0u8; 48];
    let (n, _) = socket
        .recv_from(&mut buf)
        .with_context(|| format!("recv NTP from {server}"))?;
    if n < 48 {
        return Err(anyhow!("short NTP reply"));
    }

    let secs = u32::from_be_bytes([buf[40], buf[41], buf[42], buf[43]]);
    let frac = u32::from_be_bytes([buf[44], buf[45], buf[46], buf[47]]);

    let secs_u64 = u64::from(secs).saturating_sub(NTP_UNIX_OFFSET);
    let nanos = ((frac as u128 * 1_000_000_000) >> 32) as u32;
    let st = UNIX_EPOCH + Duration::new(secs_u64, nanos);
    Ok(DateTime::<Utc>::from(st))
}

/// First successful server wins (fast failover).
pub fn ntp_beijing_from_servers(servers: &[&str]) -> Result<BeijingDateTime> {
    let mut last_err = None;
    for s in servers {
        match ntp_utc(s) {
            Ok(utc) => return Ok(utc.with_timezone(&Shanghai)),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow!("no NTP servers tried")))
}

/// Several samples from the **first** server that answers, then **median** UTC → less jitter for strike time.
pub fn ntp_beijing_robust(servers: &[&str], samples: usize) -> Result<BeijingDateTime> {
    let samples = samples.max(1).min(7);
    for s in servers {
        let mut v = Vec::with_capacity(samples);
        for _ in 0..samples {
            match ntp_utc(s) {
                Ok(t) => v.push(t),
                Err(_) => break,
            }
            thread::sleep(Duration::from_millis(12));
        }
        if v.is_empty() {
            continue;
        }
        v.sort_by_key(|u| u.timestamp_nanos_opt().unwrap_or(0));
        let picked = v[v.len() / 2];
        return Ok(picked.with_timezone(&Shanghai));
    }
    Err(anyhow!("all NTP servers failed robust probe"))
}

pub fn generate_device_id() -> String {
    let mut rng = rand::thread_rng();
    let r: f64 = rng.gen();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let data = format!("{r}-{now}");
    let mut hasher = Sha1::new();
    hasher.update(data.as_bytes());
    hex::encode(hasher.finalize()).to_uppercase()
}

/// Same order as `NScript.py` — China-first helps if you are near CN networks.
pub fn default_ntp_servers() -> Vec<&'static str> {
    vec![
        "ntp.aliyun.com",
        "ntp.tencent.com",
        "cn.pool.ntp.org",
        "edu.ntp.org.cn",
        "time.apple.com",
        "time.google.com",
        "pool.ntp.org",
    ]
}

pub fn beijing_now(start_beijing: BeijingDateTime, mono_start: std::time::Instant) -> BeijingDateTime {
    let elapsed = ChronoDuration::from_std(mono_start.elapsed())
        .unwrap_or_else(|_| ChronoDuration::zero());
    start_beijing + elapsed
}
