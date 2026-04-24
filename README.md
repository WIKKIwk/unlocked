# mi-unlock-mac

macOS uchun **Mi Community** (`c.mi.com`) cookie’sidan `new_bbs_serviceToken` olish, **NTP** ga tayangan **Asia/Shanghai** vaqtida **bootloader unlock** API ga ariza yuborish — bularning Rust da qayta yig‘ilgan versiyasi. Loyiha bitta `Cargo` paket, uchta bajariluvchi fayl va bitta yordamchi kutubxonadan iborat.

**Muhim:** Bu vosita Xiaomi xizmatiga murojaat qiladi. Foydalanish **hisobingiz** va **ularning qoidalar**i bilan chegaralanadi. Tokenlarni ommaviy repoga commit qilmang.

---

## Talablar

- macOS (Firefox cookie yo‘llari, `osascript` orqali Terminal, va hokazo shu muhitga yozilgan)
- [Rust](https://rustup.rs/) (toolchain `cargo` bilan)
- Tarmoq: **UDP 123** (NTP) va **HTTPS 443** chiqishiga ruxsat

---

## Loyiha arxitekturasi (xulosaviy)

```mermaid
flowchart TB
  subgraph L["Kutubxona lib.rs"]
    NTP[NTP SNTP, median, Pekin]
    DEV[device id SHA1]
  end

  subgraph B["Binarlar"]
    GT[get-tokens]
    AU[apply-unlock]
    MM[mi-menu]
  end

  subgraph T["Tashqi"]
    FF[(Firefox cookies)]
    APIX[(Mi API)]
    NTPD[(NTP pool)]
  end

  FF --> GT
  NTPD --> NTP
  L --> AU
  GT -->|token.txt| AU
  TS2[timeshift.txt] --> AU
  AU --> APIX
  MM -->|exec| GT
  MM -->|exec| AU
```

- **`lib`**: yagona `mi_unlock_mac` nomli kutubxona; **faqat** `apply-unlock` uni to‘g‘ridan-to‘g‘ri `use` qiladi. `get-tokens` va `mi-menu` — mustaqil binarylar.
- **Ma’lumot kontrakti** (ishchi katalog):
  - `token.txt` — qator bo‘yicha `new_bbs_serviceToken` (4 qator: FF / 2-uchun / takror / takror).
  - `timeshift.txt` — har qatorda **millisekund**; `apply-unlock` shu qator **Pekin ertasi 00:00** dan ayirib "urish" vaqtini hisoblaydi.

---

## Katalog va modullar

| Yo‘l | Vazifasi |
|------|----------|
| `src/lib.rs` | NTP (SNTP 48 bayt, transmit timestamp), `default_ntp_servers`, `ntp_beijing_robust` (3 namuna, median), `BeijingDateTime` + `beijing_now` (monotonik `Instant` qo‘shilishi) |
| `src/bin/apply_unlock.rs` | Hisob holati `GET /user/bl-switch/state`, NTP, kutish siklasi, `POST /apply/bl-auth`, javoblar bo‘yicha tsikl |
| `src/bin/get_tokens.rs` | Firefox profilidagi `cookies.sqlite`: `busy_timeout`, to‘g‘ri ochilmaganda so‘rov xatosi, **WAL+SHM** bilan vaqtinchalik papkaga nusxa, ixtiyoriy qo‘lda 2-token |
| `src/bin/mi_menu.rs` | `ratatui` + `crossterm` menyusi, `current_exe` bilan qo‘shni `get-tokens` / `apply-unlock` ni `exec` qilish |
| `Makefile` | `find src -name '*.rs'` + `Cargo.toml` + `Cargo.lock` yangiliklariga `touch` orqali **faqat kerak bo‘lganda** `cargo build --release` |

---

## Vaqt modeli (apply-unlock)

1. **Boshi**: birinchi marta NTP orqali **Pekin** vaqti olinadi (`ntp_beijing_robust`, birinchi muvaffaqiyatli server, 3 ta UTC namuna, median).
2. **Monotonik sinxron**: `std::time::Instant` nazorati ostida Pekin vaqti = `start_beijing + elapsed` (uyqu va OS vaqt o‘zgarishiga mustahkamroq, faqat taniq `Instant` oqimi).
3. **Maqsad vaqt**: ertasi kunning **00:00** (Asia/Shanghai) − `timeshift.txt` qatoridagi **ms** (nanosundagi aniqlik).
4. **Fazalar**: uzoq → qisqa uyqu, ~1.5 s oldin **qayta NTP** (tez) — drift tuzatish, keyin sub‑ms / `spin` oralig‘i.
5. **HTTP**: `tcp_nodelay`, oldindan `GET` bilan ulanish isitilishi, keyin doimiy `POST` (Python mantiqi: ba’zi muvaffaqiyatli javoblardan keyin tsikl davom etishi mumkin).

---

## Token olish (get-tokens)

1. `~/Library/Application Support/Firefox/Profiles/*/cookies.sqlite` bo‘yicha profillar aylanadi.
2. Ochish: `SQLITE_OPEN_READ_ONLY` + `busy_timeout(15s)` (Firefox **BUSY** paytini kutish).
3. Agar o‘qish yoki so‘rov xatosi: **bitta papkada** `cookies.sqlite`, `cookies.sqlite-wal`, `cookies.sqlite-shm` nusxalanadi, nusxadan o‘qiladi (qulflangan asl fayl bilan parallel).
4. So‘rov: `name = 'new_bbs_serviceToken'`.
5. Ikkinci qator: Chrome / qo‘lda (macOS Chrome cookie bazasi shifrlangan bo‘lishi mumkin — foydalanuvchi yopishtaishi).

---

## TUI (mi-menu)

- `target/release` dagi o‘z binarylari yonma-yon: `sibling()` yo‘l orqali `get-tokens` va `apply-unlock` ni chaqiradi.
- Tashqi jarayon oldin/alternativ ekran `crossterm` orqali tozalanadi, tugagach yana TUI qayta ochiladi.

---

## Xavfsizlik va repoda nima bo‘lmasligi kerak

- **`token.txt`**, **`timeshift.txt`**, shaxsiy profil nusxalari — **`.gitignore`** da.
- `cargo build` natijasi `target/` — ignore.

---

## Build va ishga tushirish

```bash
cd mi-unlock-mac
make run          # aqqili build + TUI
# yoki
cargo build --release
./target/release/mi-menu
./target/release/apply-unlock --line 1
./target/release/get-tokens
```

---

## Tuzilish diagrammasi (paket ichida)

```text
mi-unlock-mac (Crate)
├── [lib] mi_unlock_mac
│   ├── ntp_utc / ntp_beijing_from_servers / ntp_beijing_robust
│   ├── beijing_now(start, Instant)
│   └── generate_device_id()
├── [bin] apply-unlock  → uses lib
├── [bin] get-tokens    → self-contained (Firefox + file IO)
└── [bin] mi-menu       → spawns get-tokens, apply-unlock
```

---

## Eslatma

- Skript odatda **Pekin yarim tuni 00:00** atrofida urish vaqtini hisoblaydi; `timeshift.txt` orqali **ms** bo‘yicha shaxsiy tuzatish** qilinadi.
- Boshqa OS yoki rasmiy ruxsat/ToS bu yerda kafolatlanmaydi.

---

## Litsenziya

Muallif niyatiga qarab litsenziyani repoga qo‘shing; hozircha aniq litsenziya sarlavhasi yaratilmagan.
