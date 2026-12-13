//! The components rendered to HTML (no window) over a copy of the example
//! vault, and the pure helpers they use.

use std::fs;
use std::path::Path;

use super::*;
use monk_app::recent::Recent;

/// Copy `examples/vault` into a fresh folder and make it a Monk vault.
fn example_vault() -> tempfile::TempDir {
    example("vault")
}

/// Copy `examples/<name>` into a fresh folder and make it a Monk vault.
fn example(name: &str) -> tempfile::TempDir {
    fn copy(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let dest = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy(&entry.path(), &dest);
            } else {
                fs::copy(entry.path(), dest).unwrap();
            }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples")
            .join(name),
        dir.path(),
    );
    fs::create_dir_all(dir.path().join(".monk")).unwrap();
    // Long-term memory stays in the test's folder, never the user's.
    fs::write(
        dir.path().join(".monk/config.toml"),
        memory_config(dir.path()),
    )
    .unwrap();
    dir
}

/// `[memory] store` inside `vault`'s folder, for tests that write their
/// own config.
fn memory_config(vault: &Path) -> String {
    format!(
        "[memory]\nstore = {:?}\n",
        vault.join(".monk/test-memory/graph").display().to_string()
    )
}

/// The window's panes without the background tasks of [`App`]: the file
/// list, the main pane and the dialogs, with `open` opened and its first
/// block in the editor if `edit`.
#[component]
fn Harness(
    open: Option<String>,
    edit: bool,
    modal: Option<String>,
    #[props(default)] source: bool,
    #[props(default)] hover: Option<String>,
    #[props(default)] then: Option<String>,
) -> Element {
    let s = use_context::<Session>();
    let ui = Ui::provide();
    use_hook(|| {
        actions::lsp::start(&s, ui);
        // First: opening a file closes any dialog.
        actions::refresh_lists(&s, ui);
        if s.app.is_project() {
            actions::project_start(ui);
        }
        actions::restore_layout(&s, ui, open.as_deref());
        let mut m = ui.modal;
        match modal.as_deref() {
            Some(q) if q.starts_with("grep:") => {
                // `grep:<pattern>`: the project's search, found and shown
                // (run here on this thread), with a replace by `X` up for
                // review if the pattern ends in `!`.
                let (pat, review) = match q["grep:".len()..].strip_suffix('!') {
                    Some(p) => (p, true),
                    None => (&q["grep:".len()..], false),
                };
                let query = monk_editor::find::Query::plain(pat);
                let re = query.compile().unwrap();
                let found = std::sync::Mutex::new(Vec::new());
                let stop = std::sync::atomic::AtomicBool::new(false);
                monk_app::grep::search(s.app.root(), &re, &stop, &|f| {
                    found.lock().unwrap().push(f)
                });
                let mut files = found.into_inner().unwrap();
                files.sort_by(|a, b| a.path.cmp(&b.path));
                let paths: Vec<String> = files.iter().map(|f| f.path.clone()).collect();
                let mut g = ui.grep;
                let mut g = g.write();
                g.review = review.then(|| s.app.plan_replace(&paths, &re, "X", false).unwrap());
                g.query = query;
                g.files = files;
                g.status = Some("found".into());
            }
            Some("vaults") => m.set(Modal::Vaults),
            Some("settings") => m.set(Modal::Settings(monk_app::settings::Section::General)),
            Some("palette") => m.set(Modal::Palette),
            Some("workspaces") => m.set(Modal::Workspaces),
            Some("themes") => m.set(Modal::Themes),
            Some("import") => m.set(Modal::Import(crate::state::ImportTab::File)),
            Some("report") => m.set(Modal::NewReport),
            Some(other) if other.starts_with("infographic:") => {
                // `infographic:<path>`: that report shown as an infographic.
                let mut i = ui.infographic;
                i.set(Some(other["infographic:".len()..].to_owned()));
            }
            Some(other) if other.starts_with("collapse:") => {
                // `collapse:<folder>`: that folder closed in the file tree.
                let mut c = ui.collapsed;
                c.write().insert(other["collapse:".len()..].to_owned());
            }
            Some(other) if other.starts_with("claims:") => {
                // `claims:<n>`: the claims tab's page n.
                let n: usize = other["claims:".len()..].parse().unwrap();
                let mut r = ui.research;
                r.write().claims_tab = crate::state::ClaimsTab::ALL[n].0;
            }
            Some(other) if other.starts_with("similarity:") => {
                // `similarity:<n>`: bridges at n hundredths or more.
                let n: u32 = other["similarity:".len()..].parse().unwrap();
                let mut r = ui.research;
                r.write().min_similarity = n;
            }
            Some(other) if other.starts_with("bridges:") => {
                // `bridges:<n>`: the bridges tab's page n.
                let n: usize = other["bridges:".len()..].parse().unwrap();
                let mut r = ui.research;
                r.write().bridges_tab = crate::state::BridgesTab::ALL[n].0;
            }
            Some(other) if other.starts_with("promote:") => {
                // `promote:<outcome>`: the promote dialog for Dune.
                m.set(Modal::Promote(monk_app::memory::PromotePreview {
                    path: "Books/Dune.md".into(),
                    key: "vault:Books/Dune".into(),
                    outcome: match &other["promote:".len()..] {
                        "new" => "new",
                        "kept" => "kept",
                        _ => "updated",
                    },
                    bodies: false,
                    entities: 1,
                    tags: 2,
                    links: 3,
                }));
            }
            Some(other) if other.starts_with("rename:") => {
                // `rename:<path>`: the rename dialog for that note;
                // `rename:<path>#<heading>`: for one of its headings.
                use crate::state::Renaming;
                let what = match other["rename:".len()..].split_once('#') {
                    Some((path, text)) => Renaming::Heading {
                        path: path.to_owned(),
                        text: text.to_owned(),
                    },
                    None => Renaming::Note(other["rename:".len()..].to_owned()),
                };
                m.set(Modal::Rename(what));
            }
            Some(other) if other.starts_with("settings:") => {
                // `settings:<n>`: settings open at section n.
                let n: usize = other["settings:".len()..].parse().unwrap();
                m.set(Modal::Settings(monk_app::settings::Section::ALL[n]));
            }
            Some(other) => {
                // `panel:<n>`: show right-panel pane n.
                // `panel:<n>;answer`: with a finished answer in the chat.
                let (other, answer) = match other.strip_suffix(";answer") {
                    Some(o) => (o, true),
                    None => (other, false),
                };
                if let Some(n) = other
                    .strip_prefix("panel:")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    let mut p = ui.panel;
                    p.set(crate::state::Panel::ALL[n].0);
                }
                if answer {
                    use monk_app::chat::ChatEvent;
                    let text = "Two are read [[Dune]], see [[Ghost]].\n\n```chart\nfilters: file.inFolder(\"Books\")\nchart: pie\nx: status\n```\n";
                    let notes = monk_vault::Vault::open(s.app.root())
                        .unwrap()
                        .scan()
                        .unwrap()
                        .notes;
                    let mut chat = ui.chat;
                    chat.with_mut(|l| {
                        l.asked("How many books are read?");
                        l.apply(ChatEvent::Text(text.into()));
                        l.apply(ChatEvent::Sources(monk_vault::citations::check(
                            text, &notes,
                        )));
                        l.apply(ChatEvent::Answered {
                            ending: "answered".into(),
                        });
                    });
                }
            }
            None => {}
        }
        let mut src = ui.source;
        src.set(source);
        if let Some(target) = hover.clone() {
            let mut h = ui.hover;
            h.set(Some(crate::state::Hover {
                target,
                x: 10.0,
                y: 20.0,
            }));
        }
        if edit && let Some(note) = ui.note() {
            let first = blocks_of(&note.text)[0];
            actions::begin_edit(ui, first.from, first.to);
        }
    });
    // Once the server has reported problems, `then` is done.
    let ready = !ui.problems.read().is_empty();
    rsx! {
        Snippets {}
        panels::Sidebar {}
        layout::Panes {}
        panels::RightPanel {}
        Modals {}
        markdown::HoverPreview {}
        if ready && let Some(then) = then {
            Then { then }
        }
    }
}

/// Run `then` once, with the caret on the first `helper`: `complete`,
/// `hover` or `rename:<new name>`.
#[component]
fn Then(then: String) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    use_hook(|| {
        let text = ui.note().map(|n| n.text).unwrap_or_default();
        let at = text.find("helper").unwrap_or(0);
        actions::code::with_code(ui, |c| c.select(at, at));
        match then.split_once(':') {
            Some(("rename", name)) => {
                actions::lsp::rename_start(&s, ui);
                actions::lsp::rename(&s, ui, name);
            }
            _ if then == "complete" => actions::lsp::complete(&s, ui, None),
            _ if then == "hover" => actions::lsp::hover_caret(&s, ui),
            _ => panic!("no step {then}"),
        }
    });
    rsx! {}
}

/// Render the folder `root` opened as a project, its state in `data`.
fn render_project(root: &Path, data: &Path, open: Option<&str>, modal: Option<&str>) -> String {
    let session = Session::open_in(root, data).unwrap();
    assert!(session.app.is_project());
    let props = HarnessProps {
        open: open.map(str::to_owned),
        edit: false,
        modal: modal.map(str::to_owned),
        source: false,
        hover: None,
        then: None,
    };
    let mut dom = VirtualDom::new_with_props(Harness, props)
        .with_root_context(session)
        .with_root_context(vaults::RecentStore(Recent::new(data.join("cfg"))));
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

/// A small repository: code, a note, ignored build output.
fn repository() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (p, text) in [
        (
            ".gitignore",
            "target/
",
        ),
        (
            "Cargo.toml",
            "[package]
name = \"demo\"
",
        ),
        (
            "src/main.rs",
            "fn main() {
    let total = \"<b>1</b>\";
}
",
        ),
        (
            "src/util.rs",
            "pub fn total() {}
",
        ),
        (
            "target/debug/out.rs",
            "let total = 0;
",
        ),
        ("README.md", "# Demo\n\nThe total.\n"),
    ] {
        let path = dir.path().join(p);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}

fn render(vault: &Path, open: Option<&str>, edit: bool) -> String {
    render_with(
        vault,
        open,
        edit,
        None,
        &Recent::new(vault.join(".monk/test-config")),
    )
}

/// Render, then let spawned work finish (a worker thread's answer) until
/// the page passes `done`, or give up after 30 seconds.
fn render_until(vault: &Path, open: Option<&str>, done: impl Fn(&str) -> bool) -> String {
    render_until_with(vault, open, None, done)
}

/// [`render_until`] with the harness's `modal` setting.
fn render_until_with(
    vault: &Path,
    open: Option<&str>,
    modal: Option<&str>,
    done: impl Fn(&str) -> bool,
) -> String {
    let recent = Recent::new(vault.join(".monk/test-config"));
    let mut dom = dom_with(vault, open, false, modal, &recent);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        dom.process_events();
        dom.render_immediate_to_vec();
        let html = dioxus_ssr::render(&dom);
        if done(&html) || std::time::Instant::now() > deadline {
            return html;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn render_with(
    vault: &Path,
    open: Option<&str>,
    edit: bool,
    modal: Option<&str>,
    recent: &Recent,
) -> String {
    let dom = dom_with(vault, open, edit, modal, recent);
    dioxus_ssr::render(&dom)
}

fn dom_with(
    vault: &Path,
    open: Option<&str>,
    edit: bool,
    modal: Option<&str>,
    recent: &Recent,
) -> VirtualDom {
    let session = Session::open(vault).unwrap();
    let props = HarnessProps {
        open: open.map(str::to_owned),
        edit,
        modal: modal.map(str::to_owned),
        source: false,
        hover: None,
        then: None,
    };
    let mut dom = VirtualDom::new_with_props(Harness, props)
        .with_root_context(session)
        .with_root_context(vaults::RecentStore(recent.clone()));
    dom.rebuild_in_place();
    dom
}

#[test]
fn with_nothing_open_the_files_and_the_keys_show() {
    let vault = example_vault();
    let html = render(vault.path(), None, false);
    for name in ["Dune.md", "Knowledge Graph.md", "Reading.base", "Books"] {
        assert!(html.contains(name), "{name} in the file list");
    }
    assert!(html.contains("notes. Pick one on the left"));
    assert!(!html.contains("<textarea class=\"edit\""));
}

#[test]
fn a_note_shows_as_live_preview() {
    let vault = example_vault();
    let html = render(vault.path(), Some("Projects/Monk.md"), false);
    // Properties, resolved wikilinks and tags, as rendered elements.
    assert!(html.contains("aliases"));
    assert!(html.contains("class=\"wikilink\""));
    assert!(html.contains("Second Brain"));
    assert!(html.contains("#principle"));
    // Markdown syntax is drawn, not shown.
    assert!(!html.contains("[[Second Brain]]"));
    assert!(!html.contains("<textarea class=\"edit\""));
}

#[test]
fn the_edited_block_is_markdown_source() {
    let vault = example_vault();
    let html = render(vault.path(), Some("Projects/Monk.md"), true);
    assert!(html.contains("<textarea class=\"edit\""));
    assert!(html.contains("# Monk"), "the first block's source");
    // The other blocks stay rendered.
    assert!(html.contains("class=\"wikilink\""));
}

#[test]
fn note_text_is_never_html() {
    let vault = example_vault();
    fs::write(
        vault.path().join("Evil.md"),
        "<img src=x onerror=alert(1)> and <b>bold</b>\n",
    )
    .unwrap();
    let html = render(vault.path(), Some("Evil.md"), false);
    assert!(!html.contains("<img src=x"));
    assert!(!html.contains("<b>bold</b>"));
    // Shown as text: escaped, never parsed.
    assert!(html.contains("&#60;b&#62;bold&#60;/b&#62;"));
}

#[test]
fn a_base_shows_its_table() {
    let vault = example_vault();
    let html = render(vault.path(), Some("Reading.base"), false);
    for text in ["All books", "Dune.md", "Hyperion.md", "<table"] {
        assert!(html.contains(text), "{text} in the base view");
    }
}

#[test]
fn block_menu_changes() {
    let text = "# Title\n\nFirst para.\n\n- item\n";
    let blocks = blocks_of(text);
    let (title, para, item) = (&blocks[0], &blocks[1], &blocks[2]);

    let turned = menu_change(text, para, MenuAction::Turn(BlockKind::H2)).unwrap();
    assert_eq!(turned.apply(text), "# Title\n\n## First para.\n\n- item\n");
    // Turning a block into what it already is changes nothing.
    assert_eq!(
        menu_change(text, title, MenuAction::Turn(BlockKind::H1)),
        None
    );

    let down = menu_change(text, para, MenuAction::Down).unwrap();
    assert_eq!(down.apply(text), "# Title\n\n- item\n\nFirst para.\n");
    assert_eq!(menu_change(text, title, MenuAction::Up), None);

    let deleted = menu_change(text, item, MenuAction::Delete)
        .unwrap()
        .apply(text);
    assert!(!deleted.contains("item"));
    let twice = menu_change(text, para, MenuAction::Duplicate)
        .unwrap()
        .apply(text);
    assert_eq!(twice.matches("First para.").count(), 2);
}

#[test]
fn the_welcome_screen_lists_recent_vaults_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let recent = Recent::new(dir.path().join("cfg"));
    let notes = dir.path().join("Notes");
    fs::create_dir_all(notes.join(".monk")).unwrap();
    recent.touch(&notes).unwrap();
    let gone = dir.path().join("Old <b>vault</b>");
    fs::create_dir_all(gone.join(".monk")).unwrap();
    recent.touch(&gone).unwrap();
    fs::remove_dir_all(&gone).unwrap();
    let mut dom = VirtualDom::new(vaults::Welcome)
        .with_root_context(vaults::WelcomeNote(Some("Cannot open <script>".into())))
        .with_root_context(vaults::RecentStore(recent));
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    // Monk's symbol beside the name, hidden from screen readers.
    assert!(html.contains("class=\"welcome-brand\""));
    assert!(html.contains("class=\"monk-mark\"") && html.contains("viewBox=\"44 44 168 168\""));
    assert!(html.contains("class=\"monk-mark-ring\""), "the circle");
    assert!(html.contains("Notes") && html.contains(">Open<"));
    assert!(html.contains("moved or deleted"), "a vault that is gone");
    assert!(html.contains("Make it a vault"));
    // The examples built into the app, each with where its copy goes.
    assert!(html.contains("Or load an example") && html.contains(">Research example<"));
    assert!(html.contains("research-vault"), "where the copy goes");
    // Names and reasons are text.
    assert!(!html.contains("<script>") && !html.contains("<b>vault"));
    assert!(html.contains("&#60;script&#62;"));
}

#[test]
fn the_vault_switcher_leaves_out_this_vault() {
    let vault = example_vault();
    let dir = tempfile::tempdir().unwrap();
    let recent = Recent::new(dir.path().join("cfg"));
    recent.touch(vault.path()).unwrap();
    let other = dir.path().join("Work");
    fs::create_dir_all(other.join(".monk")).unwrap();
    recent.touch(&other).unwrap();
    let html = render_with(vault.path(), None, false, Some("vaults"), &recent);
    assert!(html.contains("Vaults") && html.contains("Work"));
    assert!(html.contains("class=\"vault-title\">Work<"));
    let this = vault
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(
        !html.contains(&format!("class=\"vault-title\">{this}<")),
        "this vault is not offered"
    );
}

/// The settings, open at section `sec`.
fn settings_at(vault: &Path, sec: monk_app::settings::Section, recent: &Recent) -> String {
    let n = monk_app::settings::Section::ALL
        .iter()
        .position(|x| *x == sec)
        .unwrap();
    render_with(vault, None, false, Some(&format!("settings:{n}")), recent)
}

#[test]
fn settings_show_every_key_with_its_value_page_by_page() {
    use monk_app::settings::{SETTINGS, Section};
    let vault = example_vault();
    // With SGLang chosen, the AI page shows its rows too.
    fs::write(
        vault.path().join(".monk/config.toml"),
        format!(
            "[agent]\nprovider = \"sglang\"\nmodel = \"Qwen/Qwen3-8B\"\n{}",
            memory_config(vault.path())
        ),
    )
    .unwrap();
    let recent = Recent::new(vault.path().join(".monk/test-config"));
    let html = render_with(vault.path(), None, false, Some("settings"), &recent);
    for sec in Section::ALL {
        assert!(
            html.contains(&format!(">{}</button>", sec.label())),
            "{sec:?} in the nav"
        );
    }
    assert!(html.contains("aria-current=\"page\""));
    assert!(html.contains("Review changes"));
    for sec in Section::ALL {
        let html = settings_at(vault.path(), *sec, &recent);
        for key in SETTINGS {
            // The AI page shows the provider as cards, under its label.
            assert_eq!(
                html.contains(key.label),
                key.section == *sec,
                "{} on the {sec:?} page",
                key.key
            );
        }
    }
    let general = settings_at(vault.path(), Section::Editor, &recent);
    assert!(general.contains("type=\"checkbox\""));
    let general = settings_at(vault.path(), Section::General, &recent);
    assert!(general.contains("<select"));
}

#[test]
fn the_ai_page_offers_servers_a_test_and_a_key_field() {
    use monk_app::settings::Section;
    let vault = example_vault();
    let recent = Recent::new(vault.path().join(".monk/test-config"));
    let html = settings_at(vault.path(), Section::Ai, &recent);
    assert!(html.contains("Claude API") && html.contains("Local server"));
    assert!(html.contains("role=\"radiogroup\""));
    assert!(
        html.contains("aria-checked=\"true\""),
        "the current server is chosen"
    );
    assert!(html.contains("Test connection"));
    assert!(html.contains("type=\"password\""));
    assert!(html.contains("Save key"));
    assert!(
        html.contains("claude-opus-5-5"),
        "the model field holds the model"
    );

    // A local server: its presets.
    fs::write(
        vault.path().join(".monk/config.toml"),
        "[agent]\nprovider = \"local\"\nmodel = \"qwen3-8b\"\n",
    )
    .unwrap();
    let html = settings_at(vault.path(), Section::Ai, &recent);
    assert!(html.contains("LM Studio") && html.contains("Ollama"));
    assert!(html.contains("qwen3-8b"));

    let html = settings_at(vault.path(), Section::Embeddings, &recent);
    assert!(html.contains("Local model"));
}

#[test]
fn the_ai_page_offers_claude_code_without_a_key_or_address() {
    use monk_app::settings::Section;
    let vault = example_vault();
    let recent = Recent::new(vault.path().join(".monk/test-config"));
    let html = settings_at(vault.path(), Section::Ai, &recent);
    assert!(html.contains(">Auto<") && html.contains(">Claude Code<"));
    assert!(html.contains("Other agents on this machine"));
    assert!(html.contains("Antigravity CLI") && html.contains("Cursor CLI"));
    assert!(html.contains("Grok Build"));
    // `auto` may fall back to the Claude API: its key field stays.
    assert!(html.contains("Save key"));

    fs::write(
        vault.path().join(".monk/config.toml"),
        "[agent]\nprovider = \"claude-code\"\n",
    )
    .unwrap();
    let html = settings_at(vault.path(), Section::Ai, &recent);
    assert!(!html.contains("Save key"), "Claude Code signs in by itself");
    assert!(
        !html.contains("Server address"),
        "and has no server address"
    );
    assert!(html.contains("installed and signed in"));
}

#[test]
fn the_ai_page_runs_sglang_without_a_key() {
    use monk_app::settings::Section;
    let vault = example_vault();
    let recent = Recent::new(vault.path().join(".monk/test-config"));
    let html = settings_at(vault.path(), Section::Ai, &recent);
    assert!(html.contains("uv pip install sglang"), "the SGLang card");
    assert!(
        !html.contains("Check install"),
        "its controls only once it is chosen"
    );

    fs::write(
        vault.path().join(".monk/config.toml"),
        "[agent]\nprovider = \"sglang\"\nmodel = \"Qwen/Qwen3-8B\"\n",
    )
    .unwrap();
    let html = settings_at(vault.path(), Section::Ai, &recent);
    assert!(html.contains("Qwen/Qwen3-8B"));
    assert!(html.contains("Check install") && html.contains(">Start</button>"));
    assert!(html.contains("Not running."));
    assert!(html.contains("Tool-call parser") && html.contains("GPU memory share"));
    assert!(!html.contains("Save key"), "SGLang here needs no key");
    assert!(!html.contains("Stop</button>"));
}

#[test]
fn embeds_show_the_note_part_and_media_players() {
    let vault = example_vault();
    let root = vault.path();
    fs::create_dir_all(root.join("media")).unwrap();
    fs::write(root.join("media/talk.mp4"), b"v").unwrap();
    fs::write(root.join("media/song.mp3"), b"a").unwrap();
    fs::write(root.join("media/paper.pdf"), b"%PDF").unwrap();
    fs::write(
        root.join("Part.md"),
        "# Part\n\n## Kept\n\nShown text. ^b1\n\n- [ ] a task\n\n## Other\n\nHidden text.\n",
    )
    .unwrap();
    fs::write(
        root.join("Host.md"),
        "# Host\n\n![[Part#Kept]]\n\n![[Part#^b1]]\n\n![[talk.mp4]]\n\n![[song.mp3]]\n\n![[paper.pdf#page=2]]\n\n![[Self]]\n\n![[Gone]]\n",
    )
    .unwrap();
    fs::write(root.join("Self.md"), "Me: ![[Self]]\n").unwrap();
    let html = render(root, Some("Host.md"), false);
    assert!(html.contains("class=\"embed-note\""));
    assert!(html.contains("Shown text."));
    assert!(!html.contains("Hidden text."));
    assert!(!html.contains("^b1"), "block ids are hidden");
    // The embedded task cannot be ticked from here.
    assert!(html.contains("disabled"));
    assert!(html.contains("<video class=\"embed-video\""));
    assert!(html.contains("<audio class=\"embed-audio\""));
    assert!(html.contains("<object class=\"embed-pdf\""));
    assert!(html.contains("paper.pdf#page=2"));
    assert!(html.contains("monkfile://localhost/"));
    // A note that embeds itself stops, and a missing one stays a link.
    assert_eq!(html.matches("Me: ").count(), 3);
    assert!(html.contains("wikilink embed unresolved"));
    assert!(!html.contains("https://"));
}

#[test]
fn base_blocks_render_as_tables() {
    let vault = example_vault();
    fs::write(
        vault.path().join("Shelf.md"),
        "# Shelf\n\n```base\nfilters: file.inFolder(\"Books\")\nviews:\n  - type: table\n    name: All\n  - type: table\n    name: Again\n```\n",
    )
    .unwrap();
    let html = render(vault.path(), Some("Shelf.md"), false);
    assert!(html.contains("class=\"base base-block\""));
    assert!(html.contains("Dune"), "a book row");
    assert!(html.contains(">Again<"), "view tabs");
    assert!(
        !html.contains("filters: file.inFolder"),
        "the YAML is not shown"
    );
}

#[test]
fn charts_draw_as_clean_images() {
    let vault = example_vault();
    fs::write(
        vault.path().join("Charts.md"),
        "# Charts\n\n```chart\nfilters: file.inFolder(\"Books\")\nchart: bar\nx: status\ntitle: Books <by> status\n```\n\n\
         ```base\nfilters: file.inFolder(\"Books\")\nviews:\n  - type: chart\n    name: Pie\n    chart: pie\n    x: status\n```\n",
    )
    .unwrap();
    let html = render(vault.path(), Some("Charts.md"), false);
    assert_eq!(html.matches("class=\"chart\"").count(), 2, "{html}");
    assert!(html.contains("src=\"data:image/svg+xml;base64,"));
    assert!(
        html.contains("alt=\"Bar chart of count by status."),
        "alt text"
    );
    assert!(html.contains(">Show data<"));
    assert!(!html.contains("chart: bar"), "the YAML is not shown");

    // What the image holds survives Mermaid's allowlist unchanged in kind.
    let app = monk_app::App::open(vault.path()).unwrap();
    let out = app
        .chart_block(
            "Charts.md",
            "filters: file.inFolder(\"Books\")\nx: status\n",
            None,
        )
        .unwrap();
    let clean = monk_editor::mermaid::clean_svg(&out.svg).unwrap();
    for kept in [
        "<rect",
        "<text",
        "<style>",
        "prefers-color-scheme",
        "<desc>",
    ] {
        assert!(clean.contains(kept), "{kept} kept");
    }

    // A chart Monk cannot read says why instead of drawing something.
    fs::write(
        vault.path().join("Bad.md"),
        "```chart\nchart: radar\nx: a\n```\n",
    )
    .unwrap();
    let html = render(vault.path(), Some("Bad.md"), false);
    assert!(html.contains("no chart kind"), "{html}");
}

#[test]
fn each_base_view_type_draws_its_own_layout() {
    let vault = example_vault();
    let block = |kind: &str, extra: &str| {
        format!(
            "```base\nfilters:\n  and:\n    - file.inFolder(\"Books\")\nviews:\n  - type: {kind}\n    name: V\n{extra}```\n"
        )
    };
    let cases = [
        ("table", "", "class=\"cell editable\""),
        ("cards", "    image: note.cover\n", "class=\"cards\""),
        ("list", "", "class=\"base-list\""),
        (
            "kanban",
            "    groupBy:\n      property: note.status\n",
            "class=\"board\"",
        ),
        (
            "calendar",
            "    date: note.finished\n",
            "class=\"calendar\"",
        ),
    ];
    for (kind, extra, marker) in cases {
        fs::write(
            vault.path().join("Views.md"),
            format!("# Views\n\n{}", block(kind, extra)),
        )
        .unwrap();
        let html = render(vault.path(), Some("Views.md"), false);
        assert!(html.contains(marker), "{kind}: {marker}");
        assert!(html.contains("Dune"), "{kind}: a book");
        match kind {
            "cards" => assert!(html.contains("class=\"card-cover\""), "a cover image"),
            "kanban" => {
                for column in ["done", "reading", "todo"] {
                    assert!(html.contains(&format!(">{column} <")), "column {column}");
                }
                assert!(html.contains("draggable=\"true\""));
            }
            "calendar" => {
                assert!(html.contains("class=\"calendar-grid\""));
                assert!(html.contains("No date:"), "undated books listed");
            }
            _ => {}
        }
    }
}

#[test]
fn properties_get_a_field_for_their_type() {
    let vault = example_vault();
    fs::write(
        vault.path().join("Typed.md"),
        "---\nrating: 4\ndone: true\nstarted: 2026-12-01\ntags: [a, b]\n---\n# Typed\n",
    )
    .unwrap();
    let html = render(vault.path(), Some("Typed.md"), false);
    assert!(html.contains("type=\"number\""));
    assert!(html.contains("type=\"date\""));
    assert!(html.contains("type=\"checkbox\""));
    assert!(html.contains("a, b"), "a list as one field");
    assert!(html.contains("Add a property"));
    assert!(html.contains("Edit YAML"));
}

#[test]
fn tables_show_as_a_grid_with_tools() {
    let vault = example_vault();
    fs::write(
        vault.path().join("Grid.md"),
        "# Grid\n\n| Name | Score |\n|:-----|------:|\n| **Ann** | 3 |\n",
    )
    .unwrap();
    let html = render(vault.path(), Some("Grid.md"), false);
    assert!(html.contains("table-grid"));
    assert!(
        html.contains("<strong>Ann</strong>"),
        "cells are rendered Markdown"
    );
    assert!(html.contains("text-align: right"));
    for tool in ["+ Row", "- Row", "+ Column", "- Column", "Align", "Source"] {
        assert!(html.contains(tool), "{tool}");
    }
}

#[test]
fn source_mode_is_one_textarea_with_vim_status() {
    let vault = example_vault();
    fs::write(
        vault.path().join(".monk/config.toml"),
        "[graph]\nrelate_bin = \"/nonexistent/relate\"\n[app]\nvim = true\n",
    )
    .unwrap();
    let session = Session::open(vault.path()).unwrap();
    let props = HarnessProps {
        open: Some("Projects/Monk.md".into()),
        edit: false,
        modal: None,
        source: true,
        hover: None,
        then: None,
    };
    let mut dom = VirtualDom::new_with_props(Harness, props)
        .with_root_context(session)
        .with_root_context(vaults::RecentStore(Recent::new(
            vault.path().join(".monk/test-config"),
        )));
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("class=\"edit source vim-normal\""));
    assert!(html.contains("-- NORMAL --"));
    assert!(html.contains("caret-report"));
    // The whole note, frontmatter included, is source; no blocks render.
    assert!(html.contains("[[Second Brain]]"));
    assert!(!html.contains("class=\"block\""));
}

#[test]
fn a_hovered_link_previews_its_note() {
    let vault = example_vault();
    let session = Session::open(vault.path()).unwrap();
    let props = HarnessProps {
        open: Some("Projects/Monk.md".into()),
        edit: false,
        modal: None,
        source: false,
        hover: Some("Second Brain".into()),
        then: None,
    };
    let mut dom = VirtualDom::new_with_props(Harness, props)
        .with_root_context(session)
        .with_root_context(vaults::RecentStore(Recent::new(
            vault.path().join(".monk/test-config"),
        )));
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(
        html.contains("class=\"hover-target\""),
        "resolved links can hover"
    );
    assert!(html.contains("class=\"hover-preview\""));
    assert!(html.contains("left: 22px; top: 38px"));
}

#[test]
fn code_math_and_mermaid_are_drawn_in_rust() {
    let vault = example_vault();
    fs::write(
        vault.path().join("Render.md"),
        "# Render\n\n```rust\nfn main() { let x = 42; }\n```\n\nInline $\\frac{a}{b}$ and bad $\\frac{a}$.\n\n```mermaid\nflowchart LR\n  A[Start] --> B[End]\n```\n",
    )
    .unwrap();
    let html = render(vault.path(), Some("Render.md"), false);
    assert!(html.contains("<span class=\"hl-keyword\">fn</span>"));
    assert!(html.contains("<mfrac"), "MathML elements");
    assert!(
        html.contains("class=\"math error\""),
        "bad TeX shows as source"
    );
    assert!(html.contains("<img class=\"mermaid\" src=\"data:image/svg+xml;base64,"));
    assert!(!html.contains("https://"));
    assert!(!html.contains("<script"));
}

#[test]
fn the_palette_lists_every_command_with_its_key() {
    let vault = example_vault();
    let html = render_with(
        vault.path(),
        None,
        false,
        Some("palette"),
        &Recent::new(vault.path().join(".monk/test-config")),
    );
    for c in monk_app::commands::COMMANDS {
        let escaped = c.name.replace('\'', "&#39;");
        assert!(html.contains(c.name) || html.contains(&escaped), "{}", c.id);
    }
    assert!(html.contains("Ctrl+Shift+F") || html.contains("Cmd+Shift+F"));
}

#[test]
fn every_pane_draws_for_an_open_note() {
    let vault = example_vault();
    {
        let app = monk_app::App::open(vault.path()).unwrap();
        app.toggle_bookmark("Reading.base").unwrap();
        app.toggle_bookmark("Projects/Monk.md").unwrap();
    }
    let recent = Recent::new(vault.path().join(".monk/test-config"));
    let expect = [
        "Second Brain", // backlinks
        "Second Brain", // outgoing links
        "No unlinked",  // mentions, or a hit
        "outline-item", // outline
        "tag-row",      // tags
        "Remove this bookmark",
        "No saved versions", // history
        "Search notes",
    ];
    for (n, want) in expect.iter().enumerate() {
        let html = render_with(
            vault.path(),
            Some("Projects/Monk.md"),
            false,
            Some(&format!("panel:{n}")),
            &recent,
        );
        let ok = html.contains(want) || (n == 2 && html.contains("class=\"hit\""));
        let panel = &html[html.find("panel-tabs").unwrap_or(0)..];
        let ok = ok && (panel.contains(want) || (n == 2 && panel.contains("class=\"hit\"")));
        assert!(ok, "pane {n}: {want}: {panel}");
        // The sidebar widgets.
        assert!(
            html.contains("Pinned bases") && html.contains(">Recent<"),
            "widgets"
        );
    }
}

#[test]
fn a_previewed_notes_task_boxes_cannot_be_ticked() {
    use monk_app::layout::{Direction, Layout};
    let vault = example_vault();
    let tasks = "Tasks/Write the types guide.md";
    {
        let app = monk_app::App::open(vault.path()).unwrap();
        let mut l = Layout::default();
        l.open(tasks);
        l.split(Direction::Right);
        l.open("Books/Dune.md");
        app.save_layout(&l).unwrap();
    }
    let html = render(vault.path(), None, false);
    let preview = html
        .split("class=\"pane-preview\"")
        .nth(1)
        .expect("the first pane is a preview");
    assert!(
        preview.contains("type=\"checkbox\""),
        "the task list is drawn"
    );
    for b in preview.split("type=\"checkbox\"").skip(1) {
        let tag = b.split('>').next().unwrap();
        assert!(
            tag.contains("disabled=true"),
            "a preview's box is inert: {tag}"
        );
    }
    // Open in the active pane, the same note's boxes tick.
    let html = render(vault.path(), Some(tasks), false);
    let live = html.split("<section class=\"pane active\"").nth(1).unwrap();
    let tag = live
        .split("type=\"checkbox\"")
        .nth(1)
        .unwrap()
        .split('>')
        .next()
        .unwrap();
    assert!(!tag.contains("disabled=true"), "{tag}");
}

#[test]
fn the_saved_layout_comes_back_with_tabs_splits_and_stacks() {
    use monk_app::layout::{Direction, Layout};
    let vault = example_vault();
    {
        let app = monk_app::App::open(vault.path()).unwrap();
        let mut l = Layout::default();
        l.open("Books/Dune.md");
        l.open_in_tab("Reading.base");
        l.select(0, 0);
        l.split(Direction::Right);
        l.open("Concepts/Knowledge Graph.md");
        l.open_in_tab("Books/Hyperion.md");
        l.toggle_stacked();
        l.select(1, 0);
        app.save_layout(&l).unwrap();
        app.save_named_layout("Reading", &l).unwrap();
    }
    let html = render(vault.path(), None, false);
    assert_eq!(
        html.matches("<section class=\"pane").count(),
        2,
        "two panes"
    );
    assert!(html.contains("class=\"panes\""));
    // Each tab, named without `.md`.
    for t in [
        ">Dune<",
        ">Reading.base<",
        ">Knowledge Graph<",
        ">Hyperion<",
    ] {
        assert!(html.contains(t), "tab {t}");
    }
    assert!(html.contains("class=\"tab shown active\""));
    // The first pane is not active: its note is a preview.
    assert!(html.contains("class=\"pane-preview\""));
    assert!(html.contains("class=\"editor preview\""));
    // The second is stacked: the live note and a preview column.
    assert!(html.contains("class=\"stack-column live\""));
    assert!(html.contains("class=\"stack-column\""));
    assert!(html.contains("class=\"link-button on\""), "Stack is on");

    let recent = Recent::new(vault.path().join(".monk/test-config"));
    let html = render_with(vault.path(), None, false, Some("workspaces"), &recent);
    assert!(html.contains("Workspaces") && html.contains(">Reading<"));
}

#[test]
fn a_deep_link_opens_in_the_restored_layout() {
    use monk_app::layout::Layout;
    let vault = example_vault();
    {
        let app = monk_app::App::open(vault.path()).unwrap();
        let mut l = Layout::default();
        l.open("Books/Dune.md");
        l.open_in_tab("Books/Hyperion.md");
        app.save_layout(&l).unwrap();
    }
    let html = render(vault.path(), Some("Reading.base"), false);
    assert!(html.contains(">Dune<") && html.contains(">Reading.base<"));
    assert!(
        !html.contains(">Hyperion<"),
        "it took the shown tab's place"
    );
    // The window kept the layout the deep link made.
    let app = monk_app::App::open(vault.path()).unwrap();
    assert_eq!(app.layout().current(), Some("Reading.base"));
}

#[test]
fn the_graph_view_draws_notes_as_svg_without_script() {
    let vault = example_vault();
    let has_graph = monk_app::App::open(vault.path()).unwrap().has_graph();
    // The query runs on a thread: the page says so, then draws it.
    let first = render(vault.path(), Some(monk_app::layout::GRAPH_TAB), false);
    assert!(first.contains("Loading the graph"), "{first}");
    let html = render_until(vault.path(), Some(monk_app::layout::GRAPH_TAB), |h| {
        !h.contains("Loading the graph")
    });
    assert!(html.contains(">Graph<"), "the tab");
    assert!(html.contains("aria-label=\"Graph query\""));
    if has_graph {
        assert!(html.contains("<svg class=\"graph\""), "{html}");
        assert!(html.contains("viewBox=\"0.0 0.0 1000.0 1000.0\""));
        assert!(html.contains("class=\"gnode note"));
        assert!(html.contains(">Dune<"), "a note's label");
        assert!(html.contains("<line"), "links");
    } else {
        eprintln!("`relate` not on PATH: only the error is checked");
        assert!(html.contains("needs the `relate` program"));
    }
    assert!(!html.contains("<script"));
    assert!(!html.contains("https://"));
}

#[test]
fn a_canvas_opens_as_an_editable_board() {
    let vault = example_vault();
    let html = render(vault.path(), Some("Projects/Monk board.canvas"), false);
    assert!(html.contains("class=\"canvas-stage\""));
    // A text card's Markdown, a file card's note, a group's label.
    assert!(html.contains(">Goal<"), "the text card's heading");
    assert!(html.contains("class=\"cnode text c4"), "a preset colour");
    assert!(html.contains(">Monk.md<"), "the file card's name");
    assert!(
        html.contains("class=\"cnode-label\">Monk<"),
        "the group label"
    );
    // Edges, with their label and an arrowhead where the file asks.
    assert!(html.contains(">drives<"));
    assert_eq!(
        html.matches("<polygon").count(),
        3,
        "every edge ends in an arrow by default"
    );
    assert!(html.contains("left: -420px; top: -200px; width: 300px; height: 120px;"));
    assert!(!html.contains("<script"));
}

#[test]
fn a_pdf_shows_beside_its_highlights() {
    let vault = example_vault();
    fs::write(vault.path().join("paper.pdf"), b"%PDF-1.4\n").unwrap();
    {
        let app = monk_app::App::open(vault.path()).unwrap();
        app.add_highlight(
            "paper.pdf",
            &monk_app::pdf::Highlight {
                page: 4,
                quote: "Graphs are <b>databases</b>.".into(),
                note: "Yes.".into(),
            },
        )
        .unwrap();
    }
    let html = render(vault.path(), Some("paper.pdf"), false);
    assert!(html.contains("<object class=\"pdf-object\""));
    assert!(html.contains("#page=1\""), "the first page first");
    assert!(html.contains(">Page 4<"), "the highlight's page button");
    assert!(
        html.contains("Graphs are &#60;b&#62;databases&#60;/b&#62;."),
        "text, never HTML"
    );
    assert!(html.contains("Open the highlights note"));
    assert!(html.contains("aria-label=\"Passage\""));
}

#[test]
fn css_snippets_are_listed_and_the_ones_on_styled_in() {
    let vault = example_vault();
    let dir = vault.path().join(".monk/snippets");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("red.css"), ".note-title { color: #c00; }").unwrap();
    fs::write(
        dir.join("remote.css"),
        "p { background: url(https://x.example/a.png) }",
    )
    .unwrap();
    {
        let app = monk_app::App::open(vault.path()).unwrap();
        app.set_snippet("red", true).unwrap();
        app.set_snippet("remote", true).unwrap();
    }
    let html = render(vault.path(), None, false);
    assert!(
        html.contains("<style>/* red */\n.note-title { color: #c00; }"),
        "{}",
        &html[..400.min(html.len())]
    );
    assert!(!html.contains("x.example"), "a refused snippet is not used");
    let recent = Recent::new(vault.path().join(".monk/test-config"));
    let html = settings_at(
        vault.path(),
        monk_app::settings::Section::Appearance,
        &recent,
    );
    assert!(html.contains("CSS snippets"));
    assert!(html.contains(" red") && html.contains(" remote"));
    assert!(html.contains("refused: it loads a URL"));
}

#[test]
fn settings_about_credits_amoca() {
    let vault = example_vault();
    let recent = Recent::new(vault.path().join(".monk/test-config"));
    let html = settings_at(vault.path(), monk_app::settings::Section::About, &recent);
    assert!(
        html.contains("<dt>Made by</dt><dd>AMOCA Inc.</dd>"),
        "{html}"
    );
    assert!(html.contains("Copyright (c) 2026 AMOCA Inc. All rights reserved."));
}

#[test]
fn the_agent_panel_asks_and_offers_the_mcp_queue() {
    let vault = example_vault();
    let agent = crate::state::Panel::ALL
        .iter()
        .position(|(p, _)| *p == crate::state::Panel::Agent)
        .unwrap();
    let recent = Recent::new(vault.path().join(".monk/test-config"));
    let modal = format!("panel:{agent}");
    let html = render_with(vault.path(), None, false, Some(&modal), &recent);
    assert!(html.contains("Ask about your notes"));
    assert!(html.contains("aria-label=\"Question for the agent\""));
    assert!(html.contains("writes only what you approve"));
    assert!(
        html.contains("claude-opus-5-5 \u{b7} Claude Code or Claude API"),
        "the model and server"
    );
    assert!(html.contains("AI settings"));
    assert!(!html.contains("queued by MCP clients"));

    monk_agent::pending::save(
        vault.path(),
        "create_note",
        &serde_json::json!({"path": "X.md", "content": "x", "reason": "r"}),
        "an editor",
    )
    .unwrap();
    let html = render_with(vault.path(), None, false, Some(&modal), &recent);
    assert!(html.contains("1 write queued by MCP clients."), "the queue");
}

#[test]
fn a_new_report_shows_what_it_will_send_and_a_report_shows_what_changed() {
    let vault = example_vault();
    let recent = Recent::new(vault.path().join(".monk/test-config"));
    let html = render_with(
        vault.path(),
        Some("Books/Dune.md"),
        false,
        Some("report"),
        &recent,
    );
    assert!(html.contains("New report"), "{html}");
    assert!(html.contains(">Study guide<"), "every kind is offered");
    assert!(
        html.contains("4 notes; the report goes to Reports/Briefing folder Books.md."),
        "{html}"
    );
    assert!(html.contains("What Monk counts in them"));
    assert!(html.contains(">Write report<"));

    fs::create_dir_all(vault.path().join("Reports")).unwrap();
    fs::write(
        vault.path().join("Reports/Old.md"),
        "---\ntype: Report\nkind: study-guide\ngenerated_at: 2000-01-01T00:00:00\nsources:\n  - \"[[Books/Dune]]\"\n---\n# Old\n",
    )
    .unwrap();
    let html = render(vault.path(), Some("Reports/Old.md"), false);
    assert!(html.contains("class=\"report-banner stale\""), "{html}");
    assert!(html.contains(">Study guide<"));
    assert!(html.contains("1 source changed since this report"));
    assert!(html.contains(">Regenerate<"));
    assert!(html.contains(">Infographic<") && html.contains(">PDF<"));
    assert!(html.contains(">Export HTML<"));
    assert!(
        html.contains("aria-pressed=\"true\"") && html.contains("class=\"on\""),
        "Document is shown first"
    );
    assert!(!html.contains("class=\"ig\""));
    let html = render(vault.path(), Some("Books/Dune.md"), false);
    assert!(!html.contains("report-banner"), "only reports have one");

    // The switch: the same report as an infographic, in the app.
    fs::write(
        vault.path().join("Reports/Old.md"),
        "---\ntype: Report\nkind: study-guide\ngenerated_at: 2000-01-01T00:00:00\nsources:\n  - \"[[Books/Dune]]\"\n---\n# Old\n\n## Summary\n\nDune is long [[Dune]].\n\n```chart\nchart: bar\nfilters: 'file.inFolder(\"Books\")'\nx: file.name\ny: count\n```\n\n## Key points\n\n- Read it twice [[Dune]].\n",
    )
    .unwrap();
    let html = render_with(
        vault.path(),
        Some("Reports/Old.md"),
        false,
        Some("infographic:Reports/Old.md"),
        &recent,
    );
    assert!(html.contains("class=\"ig\""), "{html}");
    assert!(html.contains(">Study guide<"));
    assert!(html.contains("class=\"ig-summary\"") && html.contains("Dune is long"));
    assert!(html.contains("class=\"ig-tile\"") && html.contains(">sources<"));
    assert!(
        html.contains("class=\"chart\""),
        "the chart is drawn: {html}"
    );
    assert!(html.contains(">Key findings<") && html.contains("Read it twice"));
    assert!(
        html.contains("title=\"Open Books/Dune.md\""),
        "a source opens its note"
    );
    assert!(!html.contains("add-block"), "no text blocks while it shows");
}

#[test]
fn an_answer_shows_its_sources_and_what_to_do_with_its_blocks() {
    let vault = example_vault();
    let agent = crate::state::Panel::ALL
        .iter()
        .position(|(p, _)| *p == crate::state::Panel::Agent)
        .unwrap();
    let recent = Recent::new(vault.path().join(".monk/test-config"));
    let modal = format!("panel:{agent};answer");
    let html = render_with(vault.path(), None, false, Some(&modal), &recent);
    assert!(html.contains("aria-label=\"Sources\""), "{html}");
    assert!(
        html.contains("title=\"Open Books/Dune.md\""),
        "a chip per source"
    );
    assert!(
        html.contains("\u{26a0} [[Ghost]]"),
        "a broken citation is flagged"
    );
    assert!(html.contains("class=\"chart\""), "the chart renders live");
    assert!(html.contains(">Insert into note<"));
    assert!(html.contains(">Save as .base<"));
    assert!(html.contains(">Save as note<"));
}

/// The bar over the panes, alone, with the appearance in `recent`'s folder.
#[component]
fn BarHarness() -> Element {
    let _ui = Ui::provide();
    rsx! { StatusBar {} }
}

fn bar(vault: &Path, recent: &Recent) -> String {
    let session = Session::open(vault).unwrap();
    let mut dom = VirtualDom::new(BarHarness)
        .with_root_context(session)
        .with_root_context(vaults::RecentStore(recent.clone()));
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn the_bar_offers_the_sides_and_shows_a_zoom() {
    use monk_app::appearance::Appearance;
    let vault = example_vault();
    let recent = Recent::new(vault.path().join(".monk/test-config"));
    let html = bar(vault.path(), &recent);
    assert!(html.contains("Hide the right panel"));
    assert!(!html.contains("Show the sidebar"), "the sidebar is open");
    assert!(!html.contains("zoom-chip"), "at 100% no zoom shows");
    let mut a = Appearance::default();
    a.sidebar.open = false;
    a.panel.open = false;
    a.zoom = 1.25;
    a.save(recent.dir()).unwrap();
    let html = bar(vault.path(), &recent);
    assert!(html.contains("Show the sidebar (Ctrl+Shift+E)"), "{html}");
    assert!(html.contains("Show the right panel"));
    assert!(html.contains(">125%</button>"));
    assert_eq!(breadcrumb("Projects/Monk.md"), ["Projects", "Monk"]);
    assert_eq!(breadcrumb(monk_app::layout::GRAPH_TAB), ["Graph"]);
}

#[test]
fn the_sidebar_lists_actions_and_closes_folders() {
    let vault = example_vault();
    let recent = Recent::new(vault.path().join(".monk/test-config"));
    let html = render_with(vault.path(), None, false, None, &recent);
    for label in [
        "Search", "Today", "New note", "Graph", "Commands", "Settings",
    ] {
        assert!(
            html.contains(&format!("<span class=\"nav-label\">{label}</span>")),
            "{label}"
        );
    }
    assert!(html.contains("Ctrl+Shift+F"), "keys are shown");
    assert!(html.contains("Hide the sidebar"));
    assert!(html.contains("class=\"resizer\""));
    assert!(html.contains("Dune"));
    assert!(html.contains("aria-expanded=\"true\""));
    let html = render_with(vault.path(), None, false, Some("collapse:Books"), &recent);
    assert!(!html.contains(">Dune.md</span>"), "inside a closed folder");
    assert!(html.contains("file folder closed"));
    assert!(html.contains(">Monk.md</span>"), "other folders stay open");
}

#[test]
fn the_appearance_page_offers_themes_mode_accent_and_zoom() {
    use monk_app::settings::Section;
    let vault = example_vault();
    let recent = Recent::new(vault.path().join(".monk/test-config"));
    let html = settings_at(vault.path(), Section::Appearance, &recent);
    assert!(html.contains("Saved for every vault and folder on this computer"));
    assert!(html.contains(">Marine</span>") && html.contains(">Classic</span>"));
    assert!(html.contains("theme-card on"), "the theme in use is marked");
    assert!(html.contains("Browse themes"));
    for m in ["System", "Light", "Dark"] {
        assert!(html.contains(&format!(">{m}</button>")), "{m}");
    }
    assert!(html.contains("aria-label=\"Cyan\""));
    assert!(html.contains(">100%</span>"));
    assert!(html.contains("CSS snippets"), "snippets stay on the page");
    // Each card's preview is its theme's variables, scoped to the card.
    assert!(html.contains(".theme-preview.tp-marine"));
    assert!(html.contains("--color-base-00: #07111c;"));
    assert!(!html.contains("https://"));
}

#[test]
fn the_theme_store_lists_local_and_cached_community_themes() {
    let vault = example_vault();
    let recent = Recent::new(vault.path().join(".monk/test-config"));
    // A theme in the vault's Obsidian folder is offered.
    let t = vault.path().join(".obsidian/themes/Paper");
    fs::create_dir_all(&t).unwrap();
    fs::write(t.join("theme.css"), ".theme-light { --accent-h: 30; }").unwrap();
    let html = render_with(vault.path(), None, false, Some("themes"), &recent);
    assert!(html.contains(">Marine</span>") && html.contains(">Paper</span>"));
    assert!(html.contains("In this vault"));
    assert!(
        html.contains("fetched from GitHub when you press Refresh"),
        "no list yet, no fetch in tests"
    );
    // A cached list is shown, its text as text.
    let themes = recent.dir().join("themes");
    fs::create_dir_all(&themes).unwrap();
    fs::write(
        themes.join("community.json"),
        r#"[{"name": "Cyber Glow", "author": "thepharaohart", "repo": "thepharaohart/Obsidian-CyberGlow", "screenshot": "Screenshot.png", "modes": ["dark", "light"]},
            {"name": "<b>Bold</b>", "author": "x", "repo": "x/bold", "modes": ["dark"]}]"#,
    )
    .unwrap();
    let html = render_with(vault.path(), None, false, Some("themes"), &recent);
    assert!(html.contains(">Cyber Glow</span>"));
    assert!(html.contains("&#60;b&#62;Bold&#60;/b&#62;") && !html.contains("<b>Bold</b>"));
    assert!(!html.contains("https://"), "no remote URL on the page");
}

#[test]
fn a_code_file_opens_in_the_code_editor() {
    let vault = example_vault();
    fs::create_dir_all(vault.path().join("src")).unwrap();
    fs::write(
        vault.path().join("src/main.rs"),
        "fn main() {\n    let s = \"<b>hi</b>\";\n}\n",
    )
    .unwrap();
    let html = render(vault.path(), Some("src/main.rs"), false);
    assert!(html.contains("class=\"code-view\""), "{html}");
    assert!(html.contains("textarea class=\"code-input\""));
    assert!(html.contains("data-line=\"1\""));
    assert!(
        html.contains("<span class=\"gutter\">3</span>"),
        "line numbers"
    );
    assert!(html.contains("class=\"hl-keyword\""), "coloured");
    assert!(html.contains("&#60;b&#62;hi"), "code is text, never markup");
    assert!(html.contains("code-line current"), "the caret's line");
    assert!(html.contains(">Rust</span>"));
    assert!(html.contains("Ln 1, Col 1"));
}

#[test]
fn a_binary_file_still_cannot_be_shown() {
    let vault = example_vault();
    fs::write(vault.path().join("blob.bin"), [0u8, 159, 146, 150]).unwrap();
    let html = render(vault.path(), Some("blob.bin"), false);
    assert!(!html.contains("code-view"));
}

#[test]
fn a_folder_without_monk_opens_as_a_project() {
    let repo = repository();
    let data = tempfile::tempdir().unwrap();
    let html = render_project(repo.path(), data.path(), None, None);
    assert!(html.contains("Files in the project"), "{html}");
    assert!(html.contains("title=\"src\""), "folders are listed");
    assert!(html.contains("title=\"Cargo.toml\""));
    assert!(!html.contains("target"), ".gitignore is followed");
    assert!(
        !html.contains("title=\"src/main.rs\""),
        "folders start closed"
    );
    // No notes features: capture, today, new note, graph, backlinks, agent.
    for gone in [
        "Quick capture",
        ">Today<",
        ">New note<",
        ">Graph<",
        ">Backlinks<",
        ">Agent<",
    ] {
        assert!(!html.contains(gone), "{gone} is not in a project");
    }
    assert!(
        html.contains("Search across files"),
        "the search pane shows"
    );
    assert!(
        html.contains("A folder open as a project: 5 files"),
        "{html}"
    );
    // Nothing was written into the folder; the lock and the state are in
    // the data folder.
    assert!(!repo.path().join(".monk").exists() && !repo.path().join(".trash").exists());
    let state = monk_app::project::state_dir_in(data.path(), repo.path());
    assert!(state.join("app.lock").is_file() && state.join("folder.txt").is_file());
}

#[test]
fn a_project_opens_code_and_its_settings_are_app_wide() {
    let repo = repository();
    let data = tempfile::tempdir().unwrap();
    let html = render_project(repo.path(), data.path(), Some("src/main.rs"), None);
    assert!(html.contains("class=\"code-view\""));
    let html = render_project(repo.path(), data.path(), None, Some("settings"));
    assert!(html.contains(">Appearance<") && html.contains(">About<"));
    assert!(
        !html.contains(">Graph<") && !html.contains(">AI<"),
        "no vault config"
    );
    let html = render_project(repo.path(), data.path(), None, Some("palette"));
    assert!(html.contains("Zoom in"));
    assert!(!html.contains("Open the graph view") && !html.contains("today's daily note"));
}

#[test]
fn search_across_files_shows_marked_lines_as_text() {
    let repo = repository();
    let data = tempfile::tempdir().unwrap();
    let html = render_project(repo.path(), data.path(), None, Some("grep:total"));
    for path in ["README.md", "src/main.rs", "src/util.rs"] {
        assert!(
            html.contains(&format!("title=\"{path}\"")),
            "{path}: {html}"
        );
    }
    assert!(!html.contains("out.rs"), "ignored files are not searched");
    assert!(html.contains("<mark>total</mark>"));
    assert!(html.contains("&#60;b&#62;1"), "code is text, never markup");
    assert!(html.contains("class=\"grep-n\">2<"), "line numbers");
}

#[test]
fn replace_across_files_is_reviewed_first() {
    let repo = repository();
    let data = tempfile::tempdir().unwrap();
    let html = render_project(repo.path(), data.path(), None, Some("grep:total!"));
    assert!(html.contains("3 replacements in 3 files"), "{html}");
    assert!(html.contains("Replace in 3 files"));
    assert!(html.contains("diff-line del") && html.contains("diff-line add"));
    // Planning wrote nothing.
    let main = fs::read_to_string(repo.path().join("src/main.rs")).unwrap();
    assert!(main.contains("total"));
}

/// A Rust project with `rust-analyzer` on the given PATH, whose servers
/// are the fake one (`monk_lsp::fake`): it reports an error at each `bad`.
struct Served {
    repo: tempfile::TempDir,
    data: tempfile::TempDir,
    bin: tempfile::TempDir,
}

fn served(trusted: bool) -> Served {
    let repo = tempfile::tempdir().unwrap();
    fs::create_dir_all(repo.path().join("src")).unwrap();
    fs::write(
        repo.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\n",
    )
    .unwrap();
    fs::write(
        repo.path().join("src/main.rs"),
        "fn main() {\n    bad();\n    helper();\n}\n\nfn helper() {}\n",
    )
    .unwrap();
    let data = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    let program = bin.path().join("rust-analyzer");
    fs::write(&program, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    }
    if trusted {
        monk_app::project::Trust::new(data.path().join("cfg"))
            .set(repo.path(), true)
            .unwrap();
    }
    Served { repo, data, bin }
}

/// Render `src/main.rs` of a [`served`] project, run `then` once the
/// server's problems are in, and wait for the page to pass `done`.
fn render_served(
    f: &Served,
    then: Option<&str>,
    modal: Option<&str>,
    done: impl Fn(&str) -> bool,
) -> String {
    let cfg = f.data.path().join("cfg");
    let path = f.bin.path().as_os_str().to_owned();
    let session = Session::open_with(f.repo.path(), f.data.path(), |root, notify| {
        let starter: monk_app::lsp::Starter = std::sync::Arc::new(|_spec, root, sink| {
            monk_lsp::fake::start("utf-16", root, serde_json::Value::Null, sink).map(|(c, _)| c)
        });
        monk_app::lsp::Lsp::with(root, &cfg, Some(path), starter, notify)
    })
    .unwrap();
    let props = HarnessProps {
        open: Some("src/main.rs".into()),
        edit: false,
        modal: modal.map(str::to_owned),
        source: false,
        hover: None,
        then: then.map(str::to_owned),
    };
    let mut dom = VirtualDom::new_with_props(Harness, props)
        .with_root_context(session)
        .with_root_context(vaults::RecentStore(Recent::new(cfg)));
    dom.rebuild_in_place();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        dom.process_events();
        dom.render_immediate_to_vec();
        let html = dioxus_ssr::render(&dom);
        if done(&html) || std::time::Instant::now() > deadline {
            return html;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn an_untrusted_folder_asks_before_a_server_starts() {
    let f = served(false);
    let html = render_served(&f, None, None, |h| h.contains("trust-banner"));
    assert!(html.contains("trust-banner"), "{html}");
    assert!(html.contains("Trust it to start rust-analyzer?"));
    assert!(html.contains(">Trust folder<") && html.contains(">Not now<"));
    assert!(!html.contains("squiggle"), "no server, no problems");
}

#[test]
fn problems_are_underlined_counted_and_listed() {
    let f = served(true);
    // Problems is pane 8.
    let html = render_served(&f, None, Some("panel:8"), |h| h.contains("squiggle"));
    assert!(
        !html.contains("trust-banner"),
        "a trusted folder is not asked"
    );
    assert!(html.contains("squiggle sq-error"), "{html}");
    assert!(html.contains("gutter mark sq-error"));
    assert!(html.contains("problems-count"));
    assert!(html.contains("bad here"), "the pane lists the message");
}

#[test]
fn completion_lists_the_servers_items() {
    let f = served(true);
    let html = render_served(&f, Some("complete"), None, |h| h.contains("code-list"));
    assert!(html.contains("code-list"), "{html}");
    for label in ["println!", "print", "fmt_all"] {
        assert!(html.contains(&format!(">{label}<")), "{label}");
    }
}

#[test]
fn hover_shows_the_servers_words_as_text() {
    let f = served(true);
    let html = render_served(&f, Some("hover"), None, |h| h.contains("code-hover"));
    assert!(html.contains("code-hover"), "{html}");
    assert!(html.contains("fn helper()"));
    assert!(
        !html.contains("<code>helper</code>"),
        "Markdown is drawn as text"
    );
}

#[test]
fn a_rename_is_reviewed_before_anything_is_written() {
    let f = served(true);
    let html = render_served(&f, Some("rename:assist"), None, |h| {
        h.contains("Rename helper")
    });
    assert!(html.contains("Rename helper to assist"), "{html}");
    assert!(html.contains("diff-line del") && html.contains("diff-line add"));
    let main = fs::read_to_string(f.repo.path().join("src/main.rs")).unwrap();
    assert!(main.contains("helper();"), "nothing written yet");
}

#[test]
fn settings_code_lists_languages_and_trusted_folders() {
    let f = served(true);
    let n = monk_app::settings::Section::ALL
        .iter()
        .position(|s| *s == monk_app::settings::Section::Code)
        .unwrap();
    let html = render_served(&f, None, Some(&format!("settings:{n}")), |h| {
        h.contains("Language servers")
    });
    assert!(html.contains("Start language servers"), "{html}");
    assert!(html.contains(">Rust<") && html.contains("rust-analyzer"));
    assert!(html.contains("This folder:") && html.contains(" trusted"));
}

// ------------------------------------------------------------ research

fn research_panel() -> String {
    let n = crate::state::Panel::ALL
        .iter()
        .position(|(p, _)| *p == crate::state::Panel::Research)
        .unwrap();
    format!("panel:{n}")
}

fn render_modal(vault: &Path, open: Option<&str>, modal: &str) -> String {
    render_with(
        vault,
        open,
        false,
        Some(modal),
        &Recent::new(vault.join(".monk/test-config")),
    )
}

#[test]
fn the_library_lists_sources_and_their_health() {
    let vault = example("research-vault");
    let html = render(vault.path(), Some(monk_app::layout::LIBRARY_TAB), false);
    for text in [
        "Library",
        "Sleep-dependent memory consolidation",
        "stickgold2005sleep",
        "Robert Stickgold",
        "Nature",
        "<table",
        // `[@walker2017why]` cites a key no note has.
        "1 citekeys no note has",
        "Add sources...",
    ] {
        assert!(html.contains(text), "{text} in the library");
    }
    // The sidebar offers the research tabs in a vault with the types.
    assert!(html.contains("Claims and evidence"));
}

#[test]
fn the_library_without_research_types_offers_them() {
    let vault = example_vault();
    let html = render(vault.path(), Some(monk_app::layout::LIBRARY_TAB), false);
    assert!(html.contains("Add them to this vault"));
    assert!(
        !html.contains("Claims and evidence"),
        "no research section in the sidebar"
    );
}

#[test]
fn citations_render_as_chips() {
    let vault = example("research-vault");
    let html = render(
        vault.path(),
        Some("Reading notes on sleep and memory.md"),
        false,
    );
    assert!(html.contains("class=\"cite\""));
    assert!(
        html.contains("Stickgold 2005"),
        "a resolved key shows author and year"
    );
    assert!(html.contains("p. 1274"), "with its locator");
    assert!(html.contains("cite-missing"), "an unknown key is marked");
    assert!(html.contains("@walker2017why"));
    assert!(
        !html.contains("[@stickgold2005sleep"),
        "the syntax is drawn, not shown"
    );
}

#[test]
fn the_research_pane_shows_a_source_and_who_cites_it() {
    let vault = example("research-vault");
    let html = render_modal(
        vault.path(),
        Some("Sources/Sleep-dependent memory consolidation.md"),
        &research_panel(),
    );
    for text in [
        "research-pane",
        "Robert Stickgold",
        "[@stickgold2005sleep]",
        "10.1038/nature04286",
        // Cited by the reading notes and named by claims.
        "Reading notes on sleep and memory",
        "Sleep consolidates declarative memory",
    ] {
        assert!(html.contains(text), "{text} in the research pane");
    }
}

#[test]
fn the_import_dialog_writes_nothing_until_approved() {
    let vault = example("research-vault");
    let before = fs::read_dir(vault.path().join("Sources")).unwrap().count();
    let html = render_modal(vault.path(), None, "import");
    assert!(html.contains("Add sources"));
    assert!(html.contains("BibTeX"));
    let after = fs::read_dir(vault.path().join("Sources")).unwrap().count();
    assert_eq!(before, after);
}

#[test]
fn the_claims_tab_weighs_each_claim() {
    let vault = example("research-vault");
    let html = render(vault.path(), Some(monk_app::layout::CLAIMS_TAB), false);
    for text in [
        "Claims and evidence",
        "Sleep consolidates declarative memory",
        "REM sleep is necessary for memory consolidation",
        "class=\"bbar\"",
        "overconfident",
        "contested",
        "Ask the agent to check...",
    ] {
        assert!(html.contains(text), "{text} in the claims tab");
    }
}

#[test]
fn the_claims_tab_boards_and_contradictions() {
    let vault = example("research-vault");
    let tab = Some(monk_app::layout::CLAIMS_TAB);
    let questions = render_modal(vault.path(), tab, "claims:1");
    for text in [
        "Why do we sleep",
        "Does dream content matter for memory",
        "Open",
        "Answered",
    ] {
        assert!(questions.contains(text), "{text} on the questions board");
    }
    let hyps = render_modal(vault.path(), tab, "claims:2");
    for text in [
        "Synaptic homeostasis hypothesis",
        "testing",
        "Its status goes against the evidence.",
    ] {
        assert!(hyps.contains(text), "{text} on the hypotheses board");
    }
    let found = render_modal(vault.path(), tab, "claims:3");
    for text in [
        "Status against evidence",
        "REM consolidation hypothesis",
        "Marked supported, but the evidence weighs 3 to 0 the other way.",
        "Dismiss",
    ] {
        assert!(found.contains(text), "{text} in the contradictions");
    }
}

#[test]
fn the_research_pane_shows_a_claims_evidence_and_provenance() {
    let vault = example("research-vault");
    let html = render_modal(
        vault.path(),
        Some("Claims/Sleep consolidates declarative memory.md"),
        &research_panel(),
    );
    for text in [
        "For (3)",
        "Against (0)",
        "Hippocampal place cells replay during sleep",
        "+ Evidence for",
        "Provenance",
        "Overnight recall dataset",
        "Why do we sleep",
    ] {
        assert!(html.contains(text), "{text} in the claim pane");
    }
}

/// The research example with the hashed embedder: no model download.
fn research_hashed() -> tempfile::TempDir {
    let vault = example("research-vault");
    fs::write(
        vault.path().join(".monk/config.toml"),
        "[embed]\nmodel = \"hash\"\n",
    )
    .unwrap();
    vault
}

#[test]
fn the_bridges_tab_suggests_alike_concepts_across_fields() {
    let vault = research_hashed();
    let html = render_until_with(
        vault.path(),
        Some(monk_app::layout::BRIDGES_TAB),
        Some("similarity:30"),
        |h| h.contains("Compared "),
    );
    for text in [
        "Bridges",
        "Compared 13 concepts, claims and hypotheses with hash-256",
        "Synaptic downscaling",
        "Weight decay",
        "Link as same_as",
        "Dismiss",
        "Ask the agent for analogies...",
    ] {
        assert!(html.contains(text), "{text} in the bridges tab");
    }
}

#[test]
fn without_a_model_the_bridges_tab_says_how_to_get_one() {
    let vault = example("research-vault");
    fs::write(
        vault.path().join(".monk/config.toml"),
        "[embed]\nmodel = \"off\"\n",
    )
    .unwrap();
    let html = render_until(vault.path(), Some(monk_app::layout::BRIDGES_TAB), |h| {
        h.contains("embedding model")
    });
    assert!(html.contains("monk model fetch"), "names the fix");
}

#[test]
fn the_bridges_concepts_and_field_map() {
    let vault = research_hashed();
    let tab = Some(monk_app::layout::BRIDGES_TAB);
    let concepts = render_modal(vault.path(), tab, "bridges:1");
    for text in ["Synaptic downscaling", "Q35831", "D012890", "Neuroscience"] {
        assert!(concepts.contains(text), "{text} in the concepts table");
    }
    let map = render_modal(vault.path(), tab, "bridges:2");
    for text in ["field-map", "Neuroscience", "Machine learning", "fm-cell"] {
        assert!(map.contains(text), "{text} in the field map");
    }
}

#[test]
fn the_research_pane_shows_a_concept_and_its_ids() {
    let vault = research_hashed();
    let html = render_modal(vault.path(), Some("Concepts/Sleep.md"), &research_panel());
    for text in [
        "Q35831",
        "D012890",
        "Find in Wikidata and MeSH...",
        "In your other vaults",
        // Read only when asked.
        "Look in long-term memory",
    ] {
        assert!(html.contains(text), "{text} in the concept pane");
    }
}

// ------------------------------------------------------------ renames

#[test]
fn the_rename_dialog_starts_from_the_current_name() {
    let vault = example_vault();
    let html = render_modal(
        vault.path(),
        Some("Concepts/Knowledge Graph.md"),
        "rename:Concepts/Knowledge Graph.md",
    );
    assert!(html.contains("Rename or move note"), "{html}");
    assert!(
        html.contains("value=\"Concepts/Knowledge Graph\""),
        "no .md"
    );
    assert!(html.contains("You review every change first"));
    let html = render_modal(
        vault.path(),
        Some("Concepts/Knowledge Graph.md"),
        "rename:Concepts/Knowledge Graph.md#Querying",
    );
    assert!(html.contains("Rename heading Querying"));
    assert!(html.contains("value=\"Querying\""));
}

#[test]
fn the_outline_offers_a_rename_and_backlinks_show_their_section() {
    let vault = example_vault();
    std::fs::write(
        vault.path().join("Section links.md"),
        "# Section links\n\nSee [[Knowledge Graph#Querying]] and [[Knowledge Graph#Gone]].\n",
    )
    .unwrap();
    let pane = |name: crate::state::Panel| {
        let n = crate::state::Panel::ALL
            .iter()
            .position(|(p, _)| *p == name)
            .unwrap();
        let html = render_modal(
            vault.path(),
            Some("Concepts/Knowledge Graph.md"),
            &format!("panel:{n}"),
        );
        html[html.find("panel-tabs").unwrap()..].to_owned()
    };
    let outline = pane(crate::state::Panel::Outline);
    assert!(outline.contains("outline-rename"), "{outline}");
    let back = pane(crate::state::Panel::Backlinks);
    let whole = back.find("Second Brain").expect("whole-note links first");
    let querying = back.find("# Querying").expect("a section group");
    let gone = back.find("# Gone (no such heading)").expect("a broken one");
    assert!(whole < querying && querying < gone, "{back}");
    assert!(back.contains("backlink-head broken"));
}

// ------------------------------------------------------------ memory

#[test]
fn the_memory_page_shows_an_empty_store_and_its_backups() {
    let vault = example_vault();
    let recent = Recent::new(vault.path().join(".monk/test-config"));
    let html = settings_at(vault.path(), monk_app::settings::Section::Memory, &recent);
    for text in [
        "Long-term memory",
        "test-memory",
        "Nothing promoted yet",
        "No Neo4j backup set up",
        "Scheduled backups are off.",
        "0 snapshot(s), keeping the newest 10.",
        "Back up now (a snapshot)",
        "Make a snapshot",
        "Open the store&#39;s folder",
        "Back up every (hours)",
    ] {
        assert!(
            html.contains(text) || html.contains(&text.replace('\'', "&#39;")),
            "{text}: {html}"
        );
    }
    assert!(html.contains("disabled"), "nothing to back up yet");
}

#[test]
fn the_promote_dialog_shows_the_dry_run() {
    let vault = example_vault();
    let html = render_modal(vault.path(), Some("Books/Dune.md"), "promote:new");
    assert!(html.contains("Promote to long-term memory"));
    assert!(html.contains("vault:Books/Dune"));
    assert!(html.contains("it will be added"));
    assert!(html.contains("not its body"));
    assert!(html.contains("With 1 entit(ies), 2 tag(s) and 3 link(s)."));
    assert!(html.contains(">Promote</button>"));
    let html = render_modal(vault.path(), Some("Books/Dune.md"), "promote:kept");
    assert!(html.contains("is newer than this note"));
    assert!(!html.contains(">Promote</button>"), "nothing to promote");
}

/// The GitHub switcher's list, drawn from a status alone.
#[component]
fn GithubHarness(status: monk_app::github::GithubStatus) -> Element {
    rsx! { github::AccountList { status, on_act: |_| {}, on_refresh: |_| {} } }
}

fn github_list(status: monk_app::github::GithubStatus) -> String {
    let mut dom = VirtualDom::new_with_props(GithubHarness, GithubHarnessProps { status });
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn the_github_switcher_lists_accounts_and_marks_the_one_in_use() {
    use monk_app::github::{Account, Choice, GithubStatus, Source};
    let account = |login: &str, active: bool| Account {
        host: "github.com".into(),
        login: login.into(),
        active,
        scopes: vec!["repo".into()],
        state: "success".into(),
        git_protocol: "https".into(),
        token_source: "keyring".into(),
    };
    let folder = std::path::PathBuf::from("/notes");
    let mut status = GithubStatus {
        folder: folder.clone(),
        gh: Ok("gh version 2.107.0".into()),
        accounts: vec![account("me", true), account("work", false)],
        choice: Some(Choice {
            account: account("me", true),
            source: Source::Active,
        }),
        problem: None,
        remote: Some("git@github.com:me/notes.git".into()),
        ssh: true,
    };
    let html = github_list(status.clone());
    assert!(html.contains("@me") && html.contains("@work"), "{html}");
    assert!(
        html.contains("in use \u{2014} gh&#39;s active account"),
        "{html}"
    );
    assert_eq!(
        html.matches(">Use here<").count(),
        1,
        "only the other account"
    );
    assert_eq!(html.matches(">Make gh&#39;s default<").count(), 1);
    assert!(html.contains("reached over SSH"));
    assert!(html.contains(">Commit as this account<"));
    assert!(!html.contains(">Use gh"), "nothing bound here to clear");

    status.choice = Some(Choice {
        account: account("work", false),
        source: Source::Bound(folder),
    });
    let html = github_list(status.clone());
    assert!(html.contains("chosen for this folder"), "{html}");
    assert!(html.contains("Use gh"), "a binding here can be cleared");

    status.gh = Err(
        "the GitHub CLI (gh) is not installed: install the GitHub CLI (https://cli.github.com)"
            .into(),
    );
    let html = github_list(status);
    assert!(html.contains("cli.github.com") && html.contains(">Check again<"));
    assert!(!html.contains("@work"));
}

/// The terminal panel alone, with `terms` in it and the panel open.
#[component]
fn TermHarness(terms: monk_app::terminal::Terminals) -> Element {
    let ui = Ui::provide();
    use_hook(move || {
        let mut t = ui.terms;
        t.set(terms.clone());
        let mut p = ui.term_panel;
        p.write().open = true;
    });
    rsx! { terminal::TerminalPanel {} }
}

fn term_panel(vault: &Path, terms: monk_app::terminal::Terminals) -> String {
    let session = Session::open(vault).unwrap();
    let mut dom = VirtualDom::new_with_props(TermHarness, TermHarnessProps { terms })
        .with_root_context(session);
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn the_terminal_panel_lists_terminals_with_their_marks() {
    use monk_app::terminal::{self as t, Terminals, Worktree};
    let vault = example_vault();
    let profiles = t::profiles(
        true,
        &|p| Some(std::path::PathBuf::from(format!("/bin/{p}"))),
        &t::TerminalConfig::default(),
    );
    let by = |id: &str| profiles.iter().find(|p| p.id == id).unwrap().clone();
    let mut terms = Terminals::default();
    let shell = terms.add(by(t::ids::SHELL), vault.path().into(), None);
    let agent = terms.add(
        by(t::ids::CLAUDE),
        vault.path().into(),
        Some(Worktree {
            path: "/tmp/wt/fix".into(),
            branch: "monk/fix".into(),
        }),
    );
    terms.get_mut(agent).unwrap().attention = true;
    terms.rename(agent, "Fix the parser");
    terms.activate(shell);
    let html = term_panel(vault.path(), terms.clone());
    assert!(html.contains("aria-label=\"Terminals\""), "{html}");
    assert!(
        html.contains("Terminals in the panel"),
        "two terminals: the list shows"
    );
    assert!(
        html.contains(">Fix the parser<") && html.contains(">Shell<"),
        "{html}"
    );
    assert_eq!(
        html.matches("class=\"term-attention\"").count(),
        1,
        "only the agent"
    );
    assert!(
        html.contains(">worktree<"),
        "the agent's own worktree is marked"
    );
    assert!(html.contains("branch monk/fix"), "{html}");
    assert!(html.contains("class=\"term-item shown\""));
    assert!(
        html.contains("Shell is not running.") && html.contains(">Start<"),
        "{html}"
    );
    assert!(html.contains("textarea") && html.contains("class=\"term-input\""));
    assert!(html.contains("reviewed: its changes to the vault wait for you"));

    // One terminal: no list, the whole width is the terminal.
    let mut one = Terminals::default();
    one.add(by(t::ids::SHELL), vault.path().into(), None);
    let html = term_panel(vault.path(), one);
    assert!(!html.contains("Terminals in the panel"), "{html}");
}

#[test]
fn terminal_runs_get_theme_classes_and_inline_colours() {
    use monk_term::{Color, Palette, Style};
    let style = Style {
        fg: Color::Ansi(1),
        bold: true,
        selected: true,
        ..Style::default()
    };
    assert_eq!(terminal::class_of(&style), "fg1 b sel");
    assert_eq!(terminal::style_of(&style, &Palette::default()), "");
    let style = Style {
        fg: Color::Rgb(255, 0, 16),
        bg: Color::Indexed(16),
        ..Style::default()
    };
    assert_eq!(terminal::class_of(&style), "");
    assert_eq!(
        terminal::style_of(&style, &Palette::default()),
        "color:#ff0010;background:#000000;"
    );
    let inverse = Style {
        fg: Color::Bg,
        bg: Color::Fg,
        ..Style::default()
    };
    assert_eq!(terminal::class_of(&inverse), "fgbg bgfg");
}

#[component]
fn WorkHarness(
    status: monk_app::github::GithubStatus,
    work: crate::state::GithubWork,
    project: bool,
) -> Element {
    rsx! {
        github::WorkView {
            status: Some(status),
            work,
            project,
            folder_name: "notes".to_owned(),
            parent: "/home/me".to_owned(),
            on_act: |_| {},
        }
    }
}

fn work_view(
    status: monk_app::github::GithubStatus,
    work: crate::state::GithubWork,
    project: bool,
) -> String {
    let mut dom = VirtualDom::new_with_props(
        WorkHarness,
        WorkHarnessProps {
            status,
            work,
            project,
        },
    );
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn the_github_pane_lists_pull_requests_or_offers_to_publish() {
    use monk_app::github::{Account, Choice, GithubStatus, Kind, Source, WorkList};
    let me = Account {
        host: "github.com".into(),
        login: "me".into(),
        active: true,
        scopes: Vec::new(),
        state: "success".into(),
        git_protocol: "https".into(),
        token_source: "keyring".into(),
    };
    let mut status = GithubStatus {
        folder: "/home/me/notes".into(),
        gh: Ok("gh version 2.107.0".into()),
        accounts: vec![me.clone()],
        choice: Some(Choice {
            account: me,
            source: Source::Active,
        }),
        problem: None,
        remote: Some("https://github.com/me/notes.git".into()),
        ssh: false,
    };
    let items = serde_json::from_value(serde_json::json!([
        {"number": 7, "title": "Fix the parser", "author": {"login": "ada"}, "state": "OPEN",
         "labels": [{"name": "bug"}], "updatedAt": "", "url": "https://github.com/me/notes/pull/7",
         "isDraft": true, "statusCheckRollup": [{"status": "COMPLETED", "conclusion": "FAILURE"}]}
    ]))
    .unwrap();
    let work = crate::state::GithubWork {
        prs: Some(WorkList {
            repo: "me/notes".into(),
            kind: Kind::Pr,
            fetched: 0,
            items,
        }),
        loaded: true,
        ..Default::default()
    };
    let html = work_view(status.clone(), work.clone(), false);
    assert!(
        html.contains(">me/notes<") && html.contains(">@me<"),
        "{html}"
    );
    assert!(html.contains("Pull requests (1)"), "{html}");
    assert!(html.contains(">#7<") && html.contains("Fix the parser"));
    assert!(html.contains("github-checks failing"));
    assert!(html.contains(">draft<") && html.contains(">bug<"));
    assert!(html.contains(">Import as note<"), "a vault imports");
    assert!(!html.contains(">Check out<"), "a vault never checks out");
    assert!(html.contains("Clone a repository"));

    let html = work_view(status.clone(), work.clone(), true);
    assert!(html.contains(">Check out<") && !html.contains(">Import as note<"));

    // Not on GitHub yet: publish it.
    status.remote = None;
    let html = work_view(status, crate::state::GithubWork::default(), false);
    assert!(html.contains("Not on GitHub"));
    assert!(
        html.contains(">Publish to GitHub<") && html.contains("value=\"notes\""),
        "{html}"
    );
}
