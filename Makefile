# Mi Unlock — macOS. token.txt / timeshift.txt shu papkada bo'lsin.
#
# make run: faqat Cargo.toml / Cargo.lock / src/*.rs o'zgarganda
#           "cargo build --release" chaqiriladi; aks holda darhol TUI.

CARGO := cargo
MENU := target/release/mi-menu
# Vaqt belgisi: manbalar yangiroq bo'lsa qayta build.
STAMP := target/release/.mi-unlock-build-stamp

# To'liq yo'l emas — bo'shliqli papkalarda Make noto'g'ri bo'lishini oldini oladi.
RUST_SRC := $(shell cd "$(CURDIR)" && find src -name '*.rs' 2>/dev/null | LC_ALL=C sort)
LOCKFILE := $(wildcard Cargo.lock)

.DEFAULT_GOAL := run

.PHONY: run run-only build clean help

help:
	@echo "make run       — kod o'zgarganda build, aks holda faqat TUI"
	@echo "make run-only  — hech qachon cargo chaqirmaydi (binary bo'lishi kerak)"
	@echo "make build     — kerak bo'lsa build + stamp yangilash"
	@echo "make clean     — cargo clean + stamp o'chirish"

# Haqiqiy fayl — o'zgarganda qayta ishlaydi
$(STAMP): Cargo.toml $(LOCKFILE) $(RUST_SRC)
	$(CARGO) build --release
	@mkdir -p "$(dir $(STAMP))"
	@touch "$(STAMP)"

build: $(STAMP)

run: $(STAMP)
	@test -f "$(MENU)" || (echo "Xato: $(MENU) yo'q. make clean && make run"; exit 1)
	@exec "$(CURDIR)/$(MENU)"

run-only:
	@test -f "$(MENU)" || (echo "Avval: make run  yoki  make build  (yo'q: $(MENU))"; exit 1)
	@exec "$(CURDIR)/$(MENU)"

clean:
	$(CARGO) clean
	@rm -f "$(STAMP)"
