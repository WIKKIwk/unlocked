//! Timed Mi Community bootloader apply — macOS port of `NScript.py`, with tighter NTP + strike timing.

use anyhow::{anyhow, Context, Result};
use chrono::{Duration as ChronoDuration, TimeZone};
use clap::Parser;
use mi_unlock_mac::{
    beijing_now, default_ntp_servers, generate_device_id, ntp_beijing_from_servers,
    ntp_beijing_robust, BeijingDateTime,
};
use serde_json::Value;
use std::fs;
use std::hint;
use std::io::{self, Write};
use std::thread;
use std::time::{Duration, Instant};

const STATE_URL: &str = "https://sgp-api.buy.mi.com/bbs/api/global/user/bl-switch/state";
const APPLY_URL: &str = "https://sgp-api.buy.mi.com/bbs/api/global/apply/bl-auth";
const SCRIPT_VERSION: &str = "mi-unlock-mac_v0.2.0-precision";

#[derive(Parser, Debug)]
#[command(about = "Send timed bootloader apply using token.txt / timeshift.txt")]
struct Args {
    /// 1-based line index in token.txt / timeshift.txt (same as Python script).
    #[arg(short, long)]
    line: Option<usize>,
}

fn read_line_file(path: &str, line_no: usize) -> Result<String> {
    let content = fs::read_to_string(path).with_context(|| format!("read {path}"))?;
    let line = content
        .lines()
        .nth(line_no.saturating_sub(1))
        .ok_or_else(|| anyhow!("{path}: line {line_no} not found"))?;
    Ok(line.trim().to_string())
}

fn prompt_line() -> Result<usize> {
    print!("[Token row number]: ");
    io::stdout().flush()?;
    let mut s = String::new();
    io::stdin().read_line(&mut s)?;
    let n: usize = s.trim().parse().context("enter a positive line number")?;
    if n == 0 {
        return Err(anyhow!("line must be >= 1"));
    }
    Ok(n)
}

fn cookie_header(token: &str, device_id: &str) -> String {
    format!(
        "new_bbs_serviceToken={token};versionCode=500411;versionName=5.4.11;deviceId={device_id};"
    )
}

fn warm_connection(client: &reqwest::blocking::Client, token: &str, device_id: &str) {
    println!("Warming TLS + connection pool (same host as apply)...");
    for i in 0..2 {
        match client
            .get(STATE_URL)
            .header("Cookie", cookie_header(token, device_id))
            .send()
        {
            Ok(_) => {}
            Err(e) if i == 0 => eprintln!("[warm] first GET failed (non-fatal): {e}"),
            Err(_) => {}
        }
    }
}

fn check_unlock(client: &reqwest::blocking::Client, token: &str, device_id: &str) -> Result<bool> {
    let url = STATE_URL;
    let resp = client
        .get(url)
        .header("Cookie", cookie_header(token, device_id))
        .send()
        .context("GET bl-switch/state")?;

    let text = resp.text().context("read state body")?;
    let v: Value = serde_json::from_str(&text).context("parse state JSON")?;

    if v.get("code").and_then(|c| c.as_i64()) == Some(100004) {
        eprintln!("[Error] Cookie expired, need an updated one.");
        let _ = io::stdin().read_line(&mut String::new());
        std::process::exit(1);
    }

    let data = v.get("data").cloned().unwrap_or(Value::Null);
    let is_pass = data.get("is_pass").and_then(|x| x.as_i64());
    let button_state = data.get("button_state").and_then(|x| x.as_i64());
    let deadline_format = data
        .get("deadline_format")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();

    match is_pass {
        Some(4) => match button_state {
            Some(1) => {
                println!("[Account status]: It is possible to send the request.");
                Ok(true)
            }
            Some(2) => {
                println!(
                    "[Account status]: Blocked to send requests until {deadline_format} (Month/Day)."
                );
                if prompt_yes_no(r#"Continue ("Yes/No")?: "#)? {
                    Ok(true)
                } else {
                    let _ = io::stdin().read_line(&mut String::new());
                    std::process::exit(0);
                }
            }
            Some(3) => {
                println!("[Account status]: The account was created less than 30 days ago.");
                if prompt_yes_no(r#"Continue ("Yes/No")?: "#)? {
                    Ok(true)
                } else {
                    let _ = io::stdin().read_line(&mut String::new());
                    std::process::exit(0);
                }
            }
            _ => {
                println!("[Account status]: Status unknown (is_pass=4).");
                let _ = io::stdin().read_line(&mut String::new());
                std::process::exit(1);
            }
        },
        Some(1) => {
            println!(
                "[Account status]: The request was approved, unlocking is possible until {deadline_format}."
            );
            let _ = io::stdin().read_line(&mut String::new());
            std::process::exit(0);
        }
        _ => {
            println!("[Account status]: Status unknown.");
            let _ = io::stdin().read_line(&mut String::new());
            std::process::exit(1);
        }
    }
}

fn prompt_yes_no(msg: &str) -> Result<bool> {
    print!("{msg}");
    io::stdout().flush()?;
    let mut s = String::new();
    io::stdin().read_line(&mut s)?;
    let t = s.trim();
    Ok(matches!(
        t,
        "y" | "Y" | "yes" | "Yes" | "YES"
    ))
}

fn compute_target(start_bj: BeijingDateTime, feed_ms: f64) -> Result<BeijingDateTime> {
    let tomorrow = start_bj.date_naive() + ChronoDuration::days(1);
    let naive_mid = tomorrow
        .and_hms_opt(0, 0, 0)
        .ok_or_else(|| anyhow!("midnight"))?;
    let midnight_tomorrow = match start_bj.timezone().from_local_datetime(&naive_mid) {
        chrono::LocalResult::Single(dt) => dt,
        chrono::LocalResult::Ambiguous(earliest, _) => earliest,
        chrono::LocalResult::None => return Err(anyhow!("no local midnight")),
    };
    let offset_ns = (feed_ms * 1_000_000.0).round() as i64;
    Ok(midnight_tomorrow - ChronoDuration::nanoseconds(offset_ns))
}

/// Coarse sleep → ~1.5s before strike: fast NTP resync → fine sleep → spin until `target`.
fn wait_until_target(
    start_bj: BeijingDateTime,
    mono: Instant,
    feed_ms: f64,
    servers: &[&str],
) -> Result<(BeijingDateTime, Instant)> {
    let mut start_bj = start_bj;
    let mut mono = mono;
    let target = compute_target(start_bj, feed_ms)?;

    println!("\nRequest to unlock bootloader");
    println!("[Offset]: {feed_ms:.2} ms.");
    println!(
        "[Waiting until]: {}",
        target.format("%Y-%m-%d %H:%M:%S%.6f")
    );
    println!("(Strike is next calendar midnight Asia/Shanghai minus offset — tune timeshift.txt if you miss the slot.)");
    println!("Don't close this window...");

    let mut did_resync = false;

    loop {
        let now = beijing_now(start_bj, mono);
        if now >= target {
            println!(
                "Current time: {}. Sending request...",
                now.format("%Y-%m-%d %H:%M:%S%.6f")
            );
            return Ok((start_bj, mono));
        }

        let rem = target.signed_duration_since(now);
        let rem_ms = rem.num_milliseconds().max(0) as u64;

        // Match Python coarse phase: >2s remaining → sleep toward ~1s ahead of target.
        if rem_ms > 2000 {
            let sleep_ms = ((rem_ms as i64 - 1000).clamp(100, 900)) as u64;
            thread::sleep(Duration::from_millis(sleep_ms));
            continue;
        }

        // Between 1.5s and 2s: step closer before resync window.
        if rem_ms > 1500 {
            let sleep_ms = ((rem_ms as i64 - 1300).clamp(5, 400)) as u64;
            thread::sleep(Duration::from_millis(sleep_ms));
            continue;
        }

        // ≤1.5s: one fast NTP anchor refresh (then fine sleep + spin).
        if !did_resync {
            match ntp_beijing_from_servers(servers) {
                Ok(fresh) => {
                    println!(
                        "[NTP resync] anchor set to {} (drift correction)",
                        fresh.format("%Y-%m-%d %H:%M:%S%.6f")
                    );
                    start_bj = fresh;
                    mono = Instant::now();
                }
                Err(e) => eprintln!("[NTP resync] skipped: {e}"),
            }
            did_resync = true;
            continue;
        }

        let now = beijing_now(start_bj, mono);
        if now >= target {
            println!(
                "Current time: {}. Sending request...",
                now.format("%Y-%m-%d %H:%M:%S%.6f")
            );
            return Ok((start_bj, mono));
        }
        let rem = target.signed_duration_since(now);
        let rem_ms = rem.num_milliseconds().max(0) as u64;

        if rem_ms > 200 {
            thread::sleep(Duration::from_micros(400));
        } else if rem_ms > 50 {
            thread::sleep(Duration::from_micros(35));
        } else {
            for _ in 0..8 {
                hint::spin_loop();
            }
        }
    }
}

fn main() -> Result<()> {
    let args = Args::parse();
    let line_no = match args.line {
        Some(n) if n >= 1 => n,
        Some(_) => return Err(anyhow!("--line must be >= 1")),
        None => prompt_line()?,
    };

    println!("{SCRIPT_VERSION}_token_#{line_no}:");
    println!("Checking account status");

    let token = read_line_file("token.txt", line_no)?;
    let shift_line = read_line_file("timeshift.txt", line_no)?;
    let feed_ms: f64 = shift_line.parse().context("parse timeshift.txt as float ms")?;

    if token.is_empty() || token == "N/A" {
        return Err(anyhow!("token.txt line {line_no} is empty or N/A"));
    }

    let device_id = generate_device_id();
    let client = reqwest::blocking::Client::builder()
        .pool_max_idle_per_host(10)
        .tcp_nodelay(true)
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(18))
        .build()
        .context("HTTP client")?;

    if !check_unlock(&client, &token, &device_id)? {
        return Ok(());
    }

    warm_connection(&client, &token, &device_id);

    println!("\nGetting current time in Beijing (median of 3 NTP samples on first working server)");
    let servers = default_ntp_servers();
    let start_bj = ntp_beijing_robust(&servers, 3).with_context(|| {
        "Can't connect with any NTP server. Check firewall / UDP port 123 / network."
    })?;
    println!(
        "[Time in Beijing]: {}",
        start_bj.format("%Y-%m-%d %H:%M:%S%.6f")
    );

    let mono = Instant::now();
    let (start_bj, mono) = wait_until_target(start_bj, mono, feed_ms, &servers)?;

    loop {
        let req_time = beijing_now(start_bj, mono);
        println!(
            "[Request]: Sending request at {} (UTC+8)",
            req_time.format("%Y-%m-%d %H:%M:%S%.6f")
        );

        let resp = client
            .post(APPLY_URL)
            .header("Cookie", cookie_header(&token, &device_id))
            .header("Content-Type", "application/json; charset=utf-8")
            .header("Accept-Encoding", "gzip, deflate, br")
            .header("User-Agent", "okhttp/4.12.0")
            .header("Connection", "keep-alive")
            .body(r#"{"is_retry":true}"#)
            .send();

        let resp = match resp {
            Ok(r) => r,
            Err(e) => {
                eprintln!("[Network error] {e}");
                continue;
            }
        };

        let resp_time = beijing_now(start_bj, mono);
        println!(
            "[Answer]: Answer received at {}",
            resp_time.format("%Y-%m-%d %H:%M:%S%.6f")
        );

        let text = match resp.text() {
            Ok(t) => t,
            Err(e) => {
                eprintln!("[Error reading body] {e}");
                continue;
            }
        };

        let v: Value = match serde_json::from_str(&text) {
            Ok(j) => j,
            Err(_) => {
                eprintln!("[Error]: The JSON could not be decoded...");
                eprintln!("[Server answer]: {text}");
                continue;
            }
        };

        let code = v.get("code").and_then(|c| c.as_i64());
        let data = v.get("data").cloned().unwrap_or(Value::Null);

        match code {
            Some(0) => {
                let apply_result = data.get("apply_result").and_then(|x| x.as_i64());
                match apply_result {
                    Some(1) => {
                        println!("[Status]: Request approved, verifying status...");
                        let _ = check_unlock(&client, &token, &device_id);
                        // Python keeps POSTing; continue hammering until terminal response.
                    }
                    Some(3) => {
                        let df = data
                            .get("deadline_format")
                            .and_then(|x| x.as_str())
                            .unwrap_or("Not specified");
                        println!("[Status]: Request not sent, The limit has been reached. Please try again after {df} (Month/Day).");
                        let _ = io::stdin().read_line(&mut String::new());
                        break;
                    }
                    Some(4) => {
                        let df = data
                            .get("deadline_format")
                            .and_then(|x| x.as_str())
                            .unwrap_or("Not specified");
                        println!("[Status]: The request was not sent, a block was imposed until {df} (Month/Day).");
                        let _ = io::stdin().read_line(&mut String::new());
                        break;
                    }
                    _ => {
                        println!("[Status]: apply_result unknown");
                        println!("[Full answer]: {v}");
                    }
                }
            }
            Some(100001) => {
                println!("[Status]: The request was rejected...");
                println!("[Full answer]: {v}");
            }
            Some(100003) => {
                println!("[Status]: The request may have been approved, checking status...");
                println!("[Full answer]: {v}");
                let _ = check_unlock(&client, &token, &device_id);
            }
            Some(c) => {
                println!("[Status]: Unknown status of the request: {c}");
                println!("[Full answer]: {v}");
            }
            None => {
                println!("[Error]: Answer does not contain the required code.");
                println!("[Full answer]: {v}");
            }
        }
    }

    Ok(())
}
