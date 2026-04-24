//! Pull `new_bbs_serviceToken` from Firefox (macOS) and optionally merge a second token;
//! writes `token.txt` like the Python helper. Can open four Terminal tabs running `apply-unlock`.

use anyhow::{Context, Result};
use rusqlite::Connection;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

const TOKEN_FILE: &str = "token.txt";
const LOGIN_URL: &str = "https://c.mi.com/global";

fn firefox_profiles_dir() -> Result<PathBuf> {
    let home = dirs::home_dir().context("could not find home directory")?;
    Ok(home.join("Library/Application Support/Firefox/Profiles"))
}

fn query_service_token(conn: &Connection) -> Result<Option<String>> {
    // Host shartisiz: barcha domenlar (c.mi.com, .mi.com, h.k.).
    let sql = "SELECT value FROM moz_cookies WHERE name = 'new_bbs_serviceToken' LIMIT 1";
    let mut stmt = conn.prepare(sql)?;
    let mut rows = stmt.query([])?;
    if let Some(row) = rows.next()? {
        let v: String = row.get(0)?;
        if !v.is_empty() {
            return Ok(Some(v));
        }
    }
    Ok(None)
}

fn open_db_readonly(path: &Path) -> Result<Connection> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("open {}", path.display()))?;
    // Firefox qulflasa SQLITE_BUSY — bir necha soniya kutib qayta urinadi.
    conn.busy_timeout(std::time::Duration::from_secs(15))
        .context("busy_timeout")?;
    Ok(conn)
}

/// Firefox WAL ishlatadi: faqat `cookies.sqlite` nusxalansa bazani ochib bo'lmasligi mumkin.
/// Shuning uchun `-wal` va `-shm` ham bor bo'lsa, ularni bir vaqtinchalik papkaga nusxalaymiz.
fn read_via_profile_copy(main_db: &Path) -> Result<Option<String>> {
    let nano = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_dir = std::env::temp_dir().join(format!(
        "mi_unlock_ff_{}_{}",
        std::process::id(),
        nano
    ));
    fs::create_dir_all(&tmp_dir).context("temp dir")?;

    let fname = main_db
        .file_name()
        .context("cookies.sqlite nomi")?
        .to_string_lossy();
    let dest_main = tmp_dir.join(fname.as_ref());
    fs::copy(main_db, &dest_main).with_context(|| format!("nusxa {}", main_db.display()))?;

    let stem = main_db.to_string_lossy();
    for suf in ["-wal", "-shm"] {
        let side = PathBuf::from(format!("{stem}{suf}"));
        if side.is_file() {
            let dest_side = tmp_dir.join(format!("{fname}{suf}"));
            fs::copy(&side, &dest_side).with_context(|| format!("nusxa {}", side.display()))?;
        }
    }

    let result = (|| {
        let conn = open_db_readonly(&dest_main)?;
        query_service_token(&conn)
    })();

    let _ = fs::remove_dir_all(&tmp_dir);
    result
}

/// Avval to'g'ridan-to'g'ri (+ busy wait); ochilsa ham so'rov locked bo'lishi mumkin — nusxa yo'li.
fn read_service_token_from_db(db: &Path) -> Result<Option<String>> {
    let try_query = |conn: &Connection| query_service_token(conn);

    match open_db_readonly(db) {
        Ok(conn) => match try_query(&conn) {
            Ok(Some(t)) => return Ok(Some(t)),
            Ok(None) => return Ok(None),
            Err(qe) => {
                eprintln!("[i] DB ochildi, lekin so'rovda xato ({qe}) — nusxa orqali urinilmoqda…");
            }
        },
        Err(e) => {
            eprintln!("[i] To'g'ridan-to'g'ri o'qib bo'lmadi ({e}).");
            eprintln!("[i] cookies.sqlite + -wal + -shm vaqtinchalik papkaga nusxalanmoqda…");
        }
    }
    match read_via_profile_copy(db) {
        Ok(v) => Ok(v),
        Err(e) => {
            eprintln!("[!] Firefox cookie bazasidan o'qib bo'lmadi: {e}");
            eprintln!("[!] 1) Firefox ni to'liq yoping: Cmd+Q yoki Activity Monitor → barcha \"Firefox\" jarayonlari → Stop.");
            eprintln!("[!] 2) Keyin shu dasturni qayta ishga tushiring.");
            eprintln!("[!] 3) Yoki Chrome’da c.mi.com → DevTools → Application → Cookies → new_bbs_serviceToken ni keyingi qadamda yopishtiring.");
            Ok(None)
        }
    }
}

fn extract_firefox_token() -> Result<Option<String>> {
    let root = firefox_profiles_dir()?;
    if !root.is_dir() {
        return Ok(None);
    }
    for entry in fs::read_dir(&root).with_context(|| format!("read {}", root.display()))? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let db = path.join("cookies.sqlite");
        if db.is_file() {
            match read_service_token_from_db(&db) {
                Ok(Some(t)) => return Ok(Some(t)),
                Ok(None) => {}
                Err(e) => eprintln!("[!] {}: {e}", db.display()),
            }
        }
    }
    Ok(None)
}

fn update_token_file(firefox: Option<&str>, chrome: Option<&str>) -> Result<()> {
    let f = firefox.map(|s| s.to_string()).unwrap_or_else(|| "N/A".to_string());
    let c = chrome.map(|s| s.to_string()).unwrap_or_else(|| "N/A".to_string());
    let lines = format!("{f}\n{c}\n{f}\n{c}\n");
    fs::write(TOKEN_FILE, lines).with_context(|| format!("write {TOKEN_FILE}"))?;
    println!("[✔] {TOKEN_FILE} updated.");
    Ok(())
}

fn prompt(msg: &str) -> Result<()> {
    print!("{msg}");
    io::stdout().flush()?;
    let mut _s = String::new();
    io::stdin().read_line(&mut _s)?;
    Ok(())
}

fn read_optional_second_token() -> Result<Option<String>> {
    println!(
        "Agar Firefox ishlamagan bo'lsa: Chrome yoki boshqa brauzerda c.mi.com → DevTools → Application → Cookies → `new_bbs_serviceToken` qiymatini shu yerga yopishtiring."
    );
    println!(
        "Keyin unlock uchun TUI da qator raqami sifatida **2** kiriting (1-qator hali N/A bo'lishi mumkin)."
    );
    println!("Ikkinchi akkaunt bo'lmasa, bo'sh qoldirish: Enter: ");
    let mut s = String::new();
    io::stdin().read_line(&mut s)?;
    let t = s.trim();
    if t.is_empty() {
        Ok(None)
    } else {
        Ok(Some(t.to_string()))
    }
}

fn sh_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn spawn_four_terminal_tabs(apply_bin: &Path, workdir: &Path) -> Result<()> {
    let apply = apply_bin
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("apply-unlock path is not UTF-8"))?;
    let wd = workdir
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("workdir is not UTF-8"))?;

    for line in 1..=4u32 {
        let shell_cmd = format!(
            "cd {} && {} --line {}",
            sh_single_quote(wd),
            sh_single_quote(apply),
            line
        );
        let escaped = shell_cmd.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!("tell application \"Terminal\" to do script \"{escaped}\"");
        Command::new("osascript")
            .args(["-e", &script])
            .status()
            .context("osascript (open Terminal tab)")?;
    }
    Ok(())
}

fn main() -> Result<()> {
    println!("get-tokens (macOS) — Firefox `new_bbs_serviceToken` → {TOKEN_FILE}");
    println!("Opening {LOGIN_URL} — log in in Firefox if you have not yet.");
    let _ = webbrowser::open(LOGIN_URL);

    prompt("When you are logged in on c.mi.com in Firefox, press Enter here... ")?;

    let firefox_token = extract_firefox_token()?;
    if let Some(ref t) = firefox_token {
        println!("[✔] Firefox token extracted ({} chars).", t.len());
    } else {
        println!("[✖] Firefox token not found. Check profile / login / site permissions.");
    }

    let chrome_token = read_optional_second_token()?;

    update_token_file(firefox_token.as_deref(), chrome_token.as_deref())?;

    println!("\nPath to `apply-unlock` binary (default: ./target/release/apply-unlock): ");
    let mut path_line = String::new();
    io::stdin().read_line(&mut path_line)?;
    let path_line = path_line.trim();
    let apply_path = if path_line.is_empty() {
        PathBuf::from("target/release/apply-unlock")
    } else {
        PathBuf::from(path_line)
    };

    let apply_path = if apply_path.is_relative() {
        std::env::current_dir()?.join(apply_path)
    } else {
        apply_path
    };

    if !apply_path.is_file() {
        eprintln!(
            "[!] Not found: {} — build with: cargo build --release",
            apply_path.display()
        );
        eprintln!("    Then run each line in a separate terminal: ./target/release/apply-unlock --line 1 … 4");
        return Ok(());
    }

    println!("Open 4 Terminal tabs with apply-unlock --line 1..4? [y/N]: ");
    let mut yn = String::new();
    io::stdin().read_line(&mut yn)?;
    if matches!(yn.trim().to_lowercase().as_str(), "y" | "yes") {
        let workdir = std::env::current_dir()?;
        spawn_four_terminal_tabs(&apply_path, &workdir)?;
    }

    Ok(())
}
