//! Oddiy TUI menyu: token olish, unlock qatori, chiqish.

use anyhow::{Context, Result};
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen};
use ratatui::layout::{Constraint, Direction, Layout, Margin};
use ratatui::prelude::*;
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph};
use std::io::{self, stdout, Write};
use std::path::PathBuf;
use std::process::Command;

const MENU_ITEMS: &[&str] = &[
    "Tokenlarni yangilash (Firefox → token.txt)",
    "Bootloader so‘rovini yuborish (apply-unlock)",
    "Chiqish",
];

enum Screen {
    Main,
    LineInput { buf: String },
}

struct App {
    screen: Screen,
    list_state: ListState,
    should_quit: bool,
    run_get_tokens_after_render: bool,
}

impl App {
    fn new() -> Self {
        let mut list_state = ListState::default();
        list_state.select(Some(0));
        Self {
            screen: Screen::Main,
            list_state,
            should_quit: false,
            run_get_tokens_after_render: false,
        }
    }
}

fn sibling_binary(name: &str) -> PathBuf {
    let mut p = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
    p.pop();
    p.push(name);
    p
}

fn setup_terminal() -> Result<Terminal<CrosstermBackend<io::Stdout>>> {
    enable_raw_mode().context("enable_raw_mode")?;
    let mut stdout = stdout();
    execute!(stdout, EnterAlternateScreen).context("EnterAlternateScreen")?;
    let backend = CrosstermBackend::new(stdout);
    Terminal::new(backend).context("Terminal::new")
}

fn restore_terminal(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> Result<()> {
    disable_raw_mode().context("disable_raw_mode")?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen).context("LeaveAlternateScreen")?;
    Ok(())
}

fn pause_shell(msg: &str) -> Result<()> {
    println!("\n{msg}");
    print!("Davom etish uchun Enter bosing… ");
    io::stdout().flush()?;
    let mut _s = String::new();
    io::stdin().read_line(&mut _s)?;
    Ok(())
}

fn run_external(bin: &str, args: &[String], term: &mut Terminal<CrosstermBackend<io::Stdout>>) -> Result<()> {
    let path = sibling_binary(bin);
    if !path.is_file() {
        restore_terminal(term)?;
        eprintln!(
            "Binary topilmadi: {}\nAvvalo: cargo build --release  (yoki make build)",
            path.display()
        );
        pause_shell("Xatolik.")?;
        setup_terminal_ui(term)?;
        return Ok(());
    }

    restore_terminal(term)?;

    let status = Command::new(&path)
        .args(args)
        .status()
        .with_context(|| format!("ishga tushirish {}", path.display()))?;

    if !status.success() {
        eprintln!("[mi-menu] jarayon kodi: {status}");
    }

    pause_shell("TUI ga qaytish uchun Enter.")?;
    setup_terminal_ui(term)?;
    Ok(())
}

fn setup_terminal_ui(term: &mut Terminal<CrosstermBackend<io::Stdout>>) -> Result<()> {
    enable_raw_mode().context("enable_raw_mode")?;
    execute!(term.backend_mut(), EnterAlternateScreen).context("EnterAlternateScreen")?;
    Ok(())
}

fn draw_main(f: &mut Frame, list_state: &mut ListState) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(6),
            Constraint::Length(3),
        ])
        .split(f.area());

    let title = Paragraph::new("Mi Unlock · macOS (Rust)")
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Xush kelibsiz "),
        )
        .centered();
    f.render_widget(title, chunks[0]);

    let items: Vec<ListItem> = MENU_ITEMS
        .iter()
        .map(|i| ListItem::new(Line::from(*i)))
        .collect();

    let list = List::new(items)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Nima qilamiz? "),
        )
        .highlight_style(
            Style::default()
                .bg(Color::Cyan)
                .fg(Color::Black)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶ ");

    f.render_stateful_widget(list, chunks[1], list_state);

    let help = Paragraph::new(
        "↑ / ↓ · tanlash   Enter · ishga tushirish   q · chiqish",
    )
    .block(Block::default().borders(Borders::ALL).title(" Boshqaruv "))
    .centered();
    f.render_widget(help, chunks[2]);
}

fn draw_line_input(f: &mut Frame, buf: &str) {
    let area = f.area().inner(Margin::new(2, 2));
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" Qator raqami (token.txt va timeshift.txt) ");
    let inner = block.inner(area);
    f.render_widget(block, area);

    let text = if buf.is_empty() {
        Line::from("Masalan: 1 yoki 2 … (raqam kiriting)")
    } else {
        Line::from(format!("{buf}_"))
    };
    let p = Paragraph::new(text).style(Style::default().fg(Color::Yellow));
    f.render_widget(p, inner);

    let help_area = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(0), Constraint::Length(1)])
        .split(f.area());
    let help = Paragraph::new("Enter · yuborish   Esc · menyuga   Backspace · o‘chirish")
        .style(Style::default().fg(Color::DarkGray));
    f.render_widget(help, help_area[1]);
}

fn on_main_key(app: &mut App, key: KeyCode) -> Result<()> {
    match key {
        KeyCode::Char('q') | KeyCode::Char('Q') => app.should_quit = true,
        KeyCode::Down => {
            let i = app.list_state.selected().unwrap_or(0);
            let next = (i + 1).min(MENU_ITEMS.len() - 1);
            app.list_state.select(Some(next));
        }
        KeyCode::Up => {
            let i = app.list_state.selected().unwrap_or(0);
            let next = i.saturating_sub(1);
            app.list_state.select(Some(next));
        }
        KeyCode::Enter => {
            let i = app.list_state.selected().unwrap_or(0);
            match i {
                0 => app.run_get_tokens_after_render = true,
                1 => {
                    app.screen = Screen::LineInput { buf: String::new() };
                }
                2 => app.should_quit = true,
                _ => {}
            }
        }
        _ => {}
    }
    Ok(())
}

fn run_app(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> Result<()> {
    let mut app = App::new();

    loop {
        if app.should_quit {
            break;
        }

        if app.run_get_tokens_after_render {
            app.run_get_tokens_after_render = false;
            run_external("get-tokens", &[], terminal)?;
        }

        terminal.draw(|f| match &mut app.screen {
            Screen::Main => draw_main(f, &mut app.list_state),
            Screen::LineInput { buf } => draw_line_input(f, buf),
        })?;

        let timeout = std::time::Duration::from_millis(250);
        if !event::poll(timeout)? {
            continue;
        }

        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match &mut app.screen {
                Screen::Main => on_main_key(&mut app, key.code)?,
                Screen::LineInput { buf } => match key.code {
                    KeyCode::Esc => {
                        app.screen = Screen::Main;
                    }
                    KeyCode::Backspace => {
                        buf.pop();
                    }
                    KeyCode::Enter => {
                        let n: usize = buf.trim().parse().unwrap_or(0);
                        if n > 0 {
                            let args = vec!["--line".to_string(), n.to_string()];
                            app.screen = Screen::Main;
                            run_external("apply-unlock", &args, terminal)?;
                        }
                    }
                    KeyCode::Char(c) if c.is_ascii_digit() => {
                        if buf.len() < 3 {
                            buf.push(c);
                        }
                    }
                    _ => {}
                },
            }
        }
    }

    Ok(())
}

fn main() -> Result<()> {
    let mut terminal = setup_terminal()?;
    let r = run_app(&mut terminal);
    let _ = restore_terminal(&mut terminal);
    r
}
