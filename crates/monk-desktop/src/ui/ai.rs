//! The AI and Embeddings pages of the settings view: which model server
//! the agent talks to (Claude Code and its own sign-in, the Claude API,
//! LM Studio or Ollama on this machine, or an SGLang server Monk starts
//! and stops), the other agent programs found on this machine, a
//! connection test that lists the server's models to pick from, the API key kept in the system keychain, the agent's limits, and
//! the local embedding model's download. Config edits go into the view's
//! `edits` like any other page; keys and downloads take effect at once.
//! The logic is `monk_app::ai`; anything that may wait runs on a thread.

use std::collections::BTreeMap;
use std::future::Future;
use std::time::Duration;

use dioxus::prelude::*;
use monk_app::ai::{self, AiStatus, ModelInfo, Source};
use monk_app::settings::Field;
use monk_app::sglang::{self, State};

use crate::session::Session;
use crate::state::Ui;
use crate::ui::settings::SettingRow;

type Edits = Signal<BTreeMap<String, String>>;

/// Run `f` on its own thread; its result when it is done.
pub(crate) fn off_thread<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> impl Future<Output = Option<T>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    async move { rx.await.ok() }
}

/// The edits as a list, for `monk_app::ai::draft`.
fn listed(edits: Edits) -> Vec<(String, String)> {
    edits.peek().clone().into_iter().collect()
}

/// `key`'s value: the edit if there is one, else what the file holds.
fn value(fields: &[Field], edits: Edits, key: &str) -> String {
    edits
        .read()
        .get(key)
        .cloned()
        .or_else(|| {
            fields
                .iter()
                .find(|f| f.setting.key == key)
                .map(|f| f.value.clone())
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq)]
enum Test {
    Idle,
    Running,
    Done(Result<Vec<ModelInfo>, String>),
}

const PROVIDERS: &[(&str, &str, &str)] = &[
    (
        "auto",
        "Auto",
        "Claude Code when it is signed in on this machine, else the Claude API.",
    ),
    (
        "claude-code",
        "Claude Code",
        "Your Claude subscription, through Claude Code on this machine. Monk sends it no key.",
    ),
    (
        "anthropic",
        "Claude API",
        "Anthropic's models over the internet. Needs an API key or `ant auth login`.",
    ),
    (
        "local",
        "Local server",
        "LM Studio or Ollama on this machine. Your notes stay on it.",
    ),
    (
        "sglang",
        "SGLang",
        "Monk starts SGLang on this machine's GPU (Linux, NVIDIA or AMD). Install it first: uv pip install sglang.",
    ),
];

#[component]
pub fn AiSettings(fields: Vec<Field>, edits: Edits) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let root = s.app.root().to_path_buf();
    let mut test = use_signal(|| Test::Idle);
    let mut status = use_signal(|| None::<Result<AiStatus, String>>);
    let mut status_round = use_signal(|| 0u64);
    // Bumped to make a field again with a value set from outside it.
    let mut url_gen = use_signal(|| 0u64);
    let mut model_gen = use_signal(|| 0u64);
    let mut key_gen = use_signal(|| 0u64);
    let mut typed_key = use_signal(String::new);

    let provider_edit = use_memo(move || edits.read().get("agent.provider").cloned());
    let root_status = root.clone();
    use_effect(move || {
        let _ = provider_edit();
        let _ = status_round();
        let list = listed(edits);
        let root = root_status.clone();
        status.set(None);
        spawn(async move {
            let got = off_thread(move || {
                ai::draft(&root, &list)
                    .map(|c| ai::status(&c.agent))
                    .map_err(|e| e.to_string())
            })
            .await;
            if let Some(r) = got {
                status.set(Some(r));
            }
        });
    });

    let provider = value(&fields, edits, "agent.provider");
    let local = provider == "local";
    let sglang_on = provider == "sglang";
    let code = provider == "claude-code";
    let others = use_hook(ai::other_agents);
    let model = value(&fields, edits, "agent.model");
    let row = |key: &str| fields.iter().find(|f| f.setting.key == key).cloned();
    let rest: Vec<Field> = fields
        .iter()
        .filter(|f| {
            !matches!(
                f.setting.key,
                "agent.provider" | "agent.base_url" | "agent.model"
            ) && !f.setting.key.starts_with("sglang.")
        })
        .cloned()
        .collect();
    let sglang_rows: Vec<Field> = fields
        .iter()
        .filter(|f| f.setting.key.starts_with("sglang."))
        .cloned()
        .collect();
    let presets: &[(&str, &str)] = if sglang_on {
        &[("SGLang", "")]
    } else if local {
        &[
            ("LM Studio", "http://localhost:1234"),
            ("Ollama", "http://localhost:11434"),
        ]
    } else {
        &[("Claude API", "")]
    };

    let root_test = root.clone();
    let run_test = move |_| {
        let cfg = match ai::draft(&root_test, &listed(edits)) {
            Ok(c) => c,
            Err(e) => return test.set(Test::Done(Err(e.to_string()))),
        };
        test.set(Test::Running);
        spawn(async move {
            let got = off_thread(move || ai::test_connection(&cfg.agent)).await;
            test.set(Test::Done(
                got.unwrap_or_else(|| Err("The test stopped.".into())),
            ));
        });
    };

    let provider_key = provider.clone();
    let save_key = move |_| {
        let key = typed_key.peek().trim().to_owned();
        if key.is_empty() {
            return ui.error("Type or paste the key first.");
        }
        let provider = provider_key.clone();
        spawn(async move {
            match off_thread(move || ai::save_key(&provider, &key)).await {
                Some(Ok(())) => {
                    ui.toast("Key saved in the system keychain", false);
                    typed_key.set(String::new());
                    key_gen += 1;
                    status_round += 1;
                    crate::actions::chat_reload(ui);
                }
                Some(Err(e)) => ui.error(e),
                None => {}
            }
        });
    };
    let provider_rm = provider.clone();
    let remove_key = move |_| {
        let provider = provider_rm.clone();
        spawn(async move {
            match off_thread(move || ai::remove_key(&provider)).await {
                Some(Ok(())) => {
                    ui.toast("Key removed from the system keychain", false);
                    status_round += 1;
                    crate::actions::chat_reload(ui);
                }
                Some(Err(e)) => ui.error(e),
                None => {}
            }
        });
    };

    let st = status();
    let code_answers = matches!(&st, Some(Ok(a)) if a.uses_claude_code());
    let saved_key = matches!(
        &st,
        Some(Ok(AiStatus {
            saved_key: Some(true),
            ..
        }))
    );

    rsx! {
        div { class: "setting-group",
            div { class: "setting-group-title", "Model server" }
            div { class: "provider-cards", role: "radiogroup", "aria-label": "Model server",
                for (id, title, blurb) in PROVIDERS.iter().copied() {
                    button {
                        key: "{id}",
                        class: if provider == id { "provider-card on" } else { "provider-card" },
                        role: "radio",
                        "aria-checked": if provider == id { "true" } else { "false" },
                        disabled: id == "sglang" && sglang::unsupported().is_some() && provider != id,
                        title: if id == "sglang" { sglang::unsupported().unwrap_or("") } else { "" },
                        onclick: move |_| {
                            edits.write().insert("agent.provider".into(), id.into());
                            test.set(Test::Idle);
                        },
                        strong { "{title}" }
                        span { class: "muted", "{blurb}" }
                    }
                }
            }
            if !code {
            if let Some(f) = row("agent.base_url") {
                SettingRow { key: "{f.setting.key}-{url_gen}", field: f, edits }
            }
            div { class: "presets",
                span { class: "muted", "Use:" }
                for (name, url) in presets.iter().copied() {
                    button {
                        key: "{name}",
                        class: "link-button",
                        title: if url.is_empty() { "The default address" } else { url },
                        onclick: move |_| {
                            edits.write().insert("agent.base_url".into(), url.into());
                            url_gen += 1;
                            test.set(Test::Idle);
                        },
                        "{name}"
                    }
                }
            }
            }
            div { class: "ai-status", role: "status",
                match &st {
                    None => rsx! { span { class: "muted", "Checking the credentials\u{2026}" } },
                    Some(Err(e)) => rsx! { span { class: "error-text", "{e}" } },
                    Some(Ok(a)) => rsx! {
                        span { class: if a.endpoint.is_err() || a.credentials.is_err() { "error-text" } else { "" }, "{a.summary()}" }
                    },
                }
            }
        }

        div { class: "setting-group",
            div { class: "setting-group-title", "Model" }
            if let Some(f) = row("agent.model") {
                SettingRow { key: "{f.setting.key}-{model_gen}", field: f, edits }
            }
            div { class: "ai-test",
                button { disabled: test() == Test::Running, onclick: run_test, "Test connection" }
                match test() {
                    Test::Idle if code => rsx! { span { class: "muted", "Checks that Claude Code is installed and signed in. Nothing is saved." } },
                    Test::Idle => rsx! { span { class: "muted", "Asks the server for its models. Nothing is saved." } },
                    Test::Running => rsx! { span { class: "muted", "Testing\u{2026}" } },
                    Test::Done(Err(e)) => rsx! { div { class: "notice", role: "alert", "{e}" } },
                    Test::Done(Ok(models)) if models.is_empty() && (code || code_answers) => rsx! {
                        span { class: "ok-text", "Claude Code is signed in and ready. It uses the model above if it names a Claude model, else its own." }
                    },
                    Test::Done(Ok(models)) if models.is_empty() => rsx! {
                        span { class: "muted", if sglang_on { "Connected, but SGLang lists no model yet." } else if local { "Connected, but no model is loaded. Download or load one in LM Studio or Ollama." } else { "Connected, but the server lists no models." } }
                    },
                    Test::Done(Ok(models)) => rsx! {
                        span { class: "ok-text",
                            if models.len() == 1 { "Connected: 1 model." } else { "Connected: {models.len()} models." }
                        }
                        select {
                            "aria-label": "The server's models",
                            onchange: move |e| {
                                let v = e.value();
                                if !v.is_empty() {
                                    edits.write().insert("agent.model".into(), v);
                                    model_gen += 1;
                                }
                            },
                            option { value: "", "Pick a model\u{2026}" }
                            for m in models {
                                option {
                                    key: "{m.id}",
                                    value: "{m.id}",
                                    selected: m.id == model,
                                    {m.display_name.clone().map_or_else(|| m.id.clone(), |d| format!("{d} ({})", m.id))}
                                }
                            }
                        }
                    },
                }
            }
        }

        if sglang_on {
            SglangGroup { fields: sglang_rows, edits }
        } else if code {
        } else {
        div { class: "setting-group",
            div { class: "setting-group-title", "API key" }
            div { class: "setting",
                label { r#for: "ai-key", if local { "Server key" } else { "Claude API key" } }
                input {
                    key: "{key_gen}",
                    id: "ai-key",
                    r#type: "password",
                    autocomplete: "off",
                    placeholder: if local { "Only if the server asks for one" } else { "sk-ant-\u{2026}" },
                    initial_value: "",
                    oninput: move |e| typed_key.set(e.value()),
                }
                div { class: "muted",
                    "Kept in the system keychain, never in the vault. "
                    {key_note(&st, local)}
                }
            }
            div { class: "actions",
                button { onclick: save_key, "Save key" }
                if saved_key {
                    button { class: "danger", onclick: remove_key, "Remove key" }
                }
            }
        }
        }

        div { class: "setting-group",
            div { class: "setting-group-title", "Other agents on this machine" }
            p { class: "muted",
                "Monk does not run these yet: each writes files by itself, past Monk's review of every change."
            }
            ul { class: "other-agents",
                for (name, program) in others.iter() {
                    li { key: "{name}",
                        strong { "{name}" }
                        match program {
                            Some(p) => rsx! { span { class: "muted", " \u{2014} found: {p.display()}" } },
                            None => rsx! { span { class: "muted", " \u{2014} not found" } },
                        }
                    }
                }
            }
        }

        div { class: "setting-group",
            div { class: "setting-group-title", "Limits" }
            for f in rest {
                SettingRow { key: "{f.setting.key}", field: f.clone(), edits }
            }
        }
    }
}

/// What the page says about the saved key.
fn key_note(st: &Option<Result<AiStatus, String>>, local: bool) -> String {
    let Some(Ok(a)) = st else {
        return String::new();
    };
    match (a.saved_key, &a.credentials) {
        (None, _) => "The system keychain cannot be reached here.".into(),
        (Some(true), Ok(Source::EnvApiKey | Source::EnvAuthToken)) => {
            "A key is saved, but the environment's key comes first.".into()
        }
        (Some(true), _) => "A key is saved.".into(),
        (Some(false), _) if local => "No key saved; most local servers need none.".into(),
        (Some(false), _) => "No key saved.".into(),
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Download {
    Idle,
    Running(String),
    Done(Result<usize, String>),
}

#[component]
pub fn EmbedSettings(fields: Vec<Field>, edits: Edits) -> Element {
    let s = use_context::<Session>();
    let root = s.app.root().to_path_buf();
    let mut download = use_signal(|| Download::Idle);
    // Bumped after a download, to look at the folder again.
    let mut looked = use_signal(|| 0u64);
    let model_edit = use_memo(move || edits.read().get("embed.model").cloned());
    let root_st = root.clone();
    let status = use_memo(move || {
        let _ = model_edit();
        let _ = looked();
        ai::draft(&root_st, &listed(edits))
            .map(|c| (ai::embed_status(&root_st, &c.embed), c.embed))
            .map_err(|e| e.to_string())
    });

    let start = move |_| {
        let Ok((_, cfg)) = status.peek().clone() else {
            return;
        };
        let root = root.clone();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Download>();
        download.set(Download::Running("Starting\u{2026}".into()));
        std::thread::spawn(move || {
            let progress = tx.clone();
            let done = ai::download_embed_model(&root, &cfg, &mut |name, size| {
                let mb = size as f64 / 1_000_000.0;
                let _ = progress.send(Download::Running(format!(
                    "Downloading {name} ({mb:.1} MB)\u{2026}"
                )));
            });
            let _ = tx.send(Download::Done(done));
        });
        spawn(async move {
            while let Some(d) = rx.recv().await {
                let finished = matches!(d, Download::Done(_));
                download.set(d);
                if finished {
                    looked += 1;
                    break;
                }
            }
        });
    };

    rsx! {
        for f in fields {
            SettingRow { key: "{f.setting.key}", field: f.clone(), edits }
        }
        div { class: "setting-group",
            div { class: "setting-group-title", "Local model" }
            match status() {
                Err(e) => rsx! { div { class: "notice", role: "alert", "{e}" } },
                Ok((st, _)) if !st.needs_download => rsx! {
                    p { class: "muted", "\"{st.model}\" needs no download." }
                },
                Ok((st, _)) => rsx! {
                    p { class: if st.downloaded { "ok-text" } else { "muted" },
                        if st.downloaded {
                            "{st.model} is downloaded, in {st.dir.display()}."
                        } else {
                            "{st.model} is not downloaded yet: about 30 MB from Hugging Face, checked against pinned digests."
                        }
                    }
                    if !st.downloaded {
                        div { class: "actions",
                            button {
                                disabled: matches!(download(), Download::Running(_)),
                                onclick: start,
                                "Download"
                            }
                        }
                    }
                },
            }
            match download() {
                Download::Idle => rsx! {},
                Download::Running(text) => rsx! { p { class: "muted", role: "status", "{text}" } },
                Download::Done(Ok(n)) => rsx! {
                    p { class: "ok-text", role: "status",
                        if n == 0 { "The model was already there." } else { "Downloaded {n} files." }
                        " Run `monk index` to embed your notes, then semantic search and the agent's semantic_search use it."
                    }
                },
                Download::Done(Err(e)) => rsx! { div { class: "notice", role: "alert", "{e}" } },
            }
        }
    }
}

/// What `Check install` found.
#[derive(Debug, Clone, PartialEq)]
enum Check {
    Idle,
    Running,
    Done(sglang::Install),
}

/// How often the page looks at the server again.
const SGLANG_TICK: Duration = Duration::from_secs(1);

/// The SGLang group: its settings, a check of the install, Start and
/// Stop, how the server is, and its log. The server belongs to this
/// window; it stops when the window closes.
#[component]
fn SglangGroup(fields: Vec<Field>, edits: Edits) -> Element {
    let s = use_context::<Session>();
    let ui = use_context::<Ui>();
    let root = s.app.root().to_path_buf();
    let app_now = s.app.clone();
    let mut server = use_signal(move || app_now.sglang_status());
    let mut busy = use_signal(|| false);
    let mut check = use_signal(|| Check::Idle);
    let mut warning = use_signal(|| None::<String>);

    let app_poll = s.app.clone();
    use_future(move || {
        let app = app_poll.clone();
        async move {
            loop {
                tokio::time::sleep(SGLANG_TICK).await;
                let now = app.sglang_status();
                // Loading shows its seconds, so it changes every tick.
                if *server.peek() != now
                    || matches!(
                        now,
                        Some(sglang::Status {
                            state: State::Loading { .. },
                            ..
                        })
                    )
                {
                    server.set(now);
                }
            }
        }
    });

    let root_check = root.clone();
    let run_check = move |_| {
        let cfg = match ai::draft(&root_check, &listed(edits)) {
            Ok(c) => c,
            Err(e) => return ui.error(e.to_string()),
        };
        check.set(Check::Running);
        spawn(async move {
            if let Some(found) = off_thread(move || sglang::check_install(&cfg.sglang.python)).await
            {
                check.set(Check::Done(found));
            }
        });
    };

    let app_start = s.app.clone();
    let start = move |_| {
        let cfg = match ai::draft(&root, &listed(edits)) {
            Ok(c) => c,
            Err(e) => return ui.error(e.to_string()),
        };
        busy.set(true);
        warning.set(None);
        let app = app_start.clone();
        spawn(async move {
            let app2 = app.clone();
            match off_thread(move || app2.sglang_start(&cfg)).await {
                Some(Ok(w)) => warning.set(w),
                Some(Err(e)) => ui.error(e),
                None => {}
            }
            server.set(app.sglang_status());
            busy.set(false);
        });
    };

    let app_stop = s.app.clone();
    let stop = move |_| {
        busy.set(true);
        let app = app_stop.clone();
        spawn(async move {
            let app2 = app.clone();
            off_thread(move || app2.sglang_stop()).await;
            server.set(app.sglang_status());
            busy.set(false);
        });
    };

    let running = matches!(
        server(),
        Some(sglang::Status {
            state: State::Loading { .. } | State::Ready { .. },
            ..
        })
    );

    rsx! {
        div { class: "setting-group",
            div { class: "setting-group-title", "SGLang" }
            if let Some(why) = sglang::unsupported() {
                div { class: "notice", role: "alert", "{why}" }
            }
            p { class: "muted",
                "Monk runs your own SGLang install: python -m sglang.launch_server with the model above (a Hugging Face repository such as Qwen/Qwen3-8B, or a folder), on this machine only. The first start downloads the model. Save the settings so the agent uses it."
            }
            for f in fields {
                SettingRow { key: "{f.setting.key}", field: f.clone(), edits }
            }
            div { class: "actions",
                button { disabled: check() == Check::Running, onclick: run_check, "Check install" }
                if running {
                    button { class: "danger", disabled: busy(), onclick: stop, "Stop" }
                } else {
                    button { disabled: busy() || sglang::unsupported().is_some(), onclick: start, "Start" }
                }
            }
            match check() {
                Check::Idle => rsx! {},
                Check::Running => rsx! { p { class: "muted", role: "status", "Checking\u{2026}" } },
                Check::Done(found) => rsx! {
                    ul { class: "sglang-check",
                        match found.sglang {
                            Ok(v) => rsx! { li { class: "ok-text", "SGLang {v}" } },
                            Err(e) => rsx! { li { class: "error-text", "{e}" } },
                        }
                        match found.gpu {
                            Ok(g) => rsx! { li { class: "ok-text", "GPU: {g}" } },
                            Err(e) => rsx! { li { class: "error-text", "{e}" } },
                        }
                    }
                },
            }
            if let Some(w) = warning() {
                div { class: "notice", role: "alert", "{w}" }
            }
            div { class: "sglang-state", role: "status",
                {state_line(server().as_ref(), busy())}
            }
            if let Some(st) = server() {
                if !st.logs.is_empty() {
                    details { class: "sglang-log",
                        summary { "Log ({st.logs.len()} lines)" }
                        pre { {st.logs.join("\n")} }
                    }
                }
            }
        }
    }
}

/// One line about the server.
fn state_line(st: Option<&sglang::Status>, busy: bool) -> Element {
    match st {
        None if busy => rsx! { span { class: "muted", "Working\u{2026}" } },
        None => rsx! { span { class: "muted", "Not running." } },
        Some(sglang::Status {
            state: State::Loading { since },
            url,
            ..
        }) => {
            let secs = since.elapsed().as_secs();
            rsx! { span { class: "muted", "Loading the model at {url} ({secs} s)\u{2026}" } }
        }
        Some(sglang::Status {
            state: State::Ready { .. },
            url,
            ..
        }) => {
            rsx! { span { class: "ok-text", "Ready at {url}." } }
        }
        Some(sglang::Status {
            state: State::Exited(why),
            ..
        }) => {
            rsx! { span { class: "error-text", "Stopped: {why}" } }
        }
    }
}
