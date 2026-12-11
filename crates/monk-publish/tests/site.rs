//! Building a site from a vault and exporting single notes.

// Test helpers unwrap like the tests do (clippy.toml covers only #[test] fns).
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;

use monk_core::NoteId;
use monk_publish::{MARKER, PublishError, SiteOptions, build_site, export_note};
use monk_vault::Vault;

fn vault() -> (tempfile::TempDir, Vault) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let write = |rel: &str, text: &[u8]| {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    };
    write(
        "Notes/Public.md",
        b"---\npublish: true\ntags: [garden]\n---\n# Public\n\nSee [[Other#Part two|the other]], [[Diary]] and [x](../Diary.md).\n\n%%remember the Diary password%%\n\n![[pic.png]]\n",
    );
    write("Other.md", b"---\npublish: true\n---\nBack to [[Public]].\n\n## Part two\n\n<script>alert(1)</script>\n");
    write("Diary.md", b"Very private words.\n");
    write("Draft.md", b"---\npublish: false\n---\nnot yet\n");
    write("img/pic.png", b"\x89PNG fake");
    let vault = Vault::open(root).unwrap();
    (dir, vault)
}

fn text(site: &monk_publish::Site, path: &str) -> String {
    String::from_utf8(site.files[path].clone()).unwrap()
}

#[test]
fn publishes_only_marked_notes_without_leaks() {
    let (_dir, vault) = vault();
    let notes = vault.scan().unwrap().notes;
    let opts = SiteOptions {
        title: "Garden".into(),
        home: Some(NoteId::from("Notes/Public")),
        all: false,
    };
    let site = build_site(&vault, &notes, &opts).unwrap();
    let urls: Vec<_> = site.pages.iter().map(|p| p.url.as_str()).collect();
    assert_eq!(urls, ["other.html", "notes-public.html"]);
    assert_eq!(site.assets, ["img/pic.png"]);
    assert_eq!(site.hidden_links, 2, "[[Diary]] and the Markdown link");

    let public = text(&site, "notes-public.html");
    assert!(
        public.contains("href=\"other.html#part-two\">the other</a>"),
        "{public}"
    );
    assert!(
        public.contains("<span class=\"unlinked\">Diary</span>"),
        "{public}"
    );
    assert!(public.contains("<img src=\"assets/pic.png\""), "{public}");
    assert!(public.contains("<span class=\"tag\">#garden</span>"));
    assert!(public.contains("Linked from (1)") && public.contains("href=\"other.html\""));
    assert_eq!(
        public.matches("<h1").count(),
        1,
        "the note's own H1 is the title"
    );
    let other = text(&site, "other.html");
    assert!(!other.contains("<script>alert"), "note HTML is escaped");

    for (path, bytes) in &site.files {
        let s = String::from_utf8_lossy(bytes);
        assert!(!s.contains("Very private"), "{path} leaks a private note");
        assert!(!s.contains("password"), "{path} leaks a comment");
        assert!(!s.contains("Diary.md"), "{path} leaks a private path");
        assert!(!s.contains("not yet"), "{path} leaks a publish: false note");
        assert!(!s.contains("https://"), "{path} loads something remote");
    }
    assert!(text(&site, "index.html").contains("All notes (2)"));
    assert!(text(&site, "search-index.js").starts_with("window.MONK_SEARCH = [{\"t\":\"Other\""));
    let graph = text(&site, "graph.html");
    assert!(
        graph.contains("\"Notes/Public\":\"notes-public.html\""),
        "graph nodes open pages"
    );
}

#[test]
fn all_publishes_unmarked_notes_but_not_opted_out_ones() {
    let (_dir, vault) = vault();
    let notes = vault.scan().unwrap().notes;
    let opts = SiteOptions {
        all: true,
        ..SiteOptions::default()
    };
    let site = build_site(&vault, &notes, &opts).unwrap();
    let titles: Vec<_> = site.pages.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(titles, ["Diary", "Other", "Public"]);
    let bad_home = SiteOptions {
        home: Some(NoteId::from("Draft")),
        ..SiteOptions::default()
    };
    assert!(matches!(
        build_site(&vault, &notes, &bad_home),
        Err(PublishError::Refused(_))
    ));
}

#[test]
fn writes_only_where_it_may() {
    let (dir, vault) = vault();
    let notes = vault.scan().unwrap().notes;
    let site = build_site(&vault, &notes, &SiteOptions::default()).unwrap();
    let root = dir.path();
    assert!(
        site.write(&root.join("site"), root).is_err(),
        "among the notes"
    );
    assert!(site.write(root, root).is_err(), "the vault itself");
    let out = root.join(".monk/site");
    site.write(&out, root).unwrap();
    assert!(out.join(MARKER).is_file() && out.join("assets/pic.png").is_file());
    fs::write(out.join("stale.html"), "old").unwrap();
    site.write(&out, root).unwrap();
    assert!(
        !out.join("stale.html").exists(),
        "an earlier site is replaced"
    );

    let other = tempfile::tempdir().unwrap();
    fs::write(other.path().join("mine.txt"), "keep").unwrap();
    assert!(
        site.write(other.path(), root).is_err(),
        "a folder we did not make"
    );
    assert_eq!(
        fs::read_to_string(other.path().join("mine.txt")).unwrap(),
        "keep"
    );
    assert!(!Path::new(&root.join("site")).exists());
}

#[test]
fn export_is_one_self_contained_page() {
    let (_dir, vault) = vault();
    let notes = vault.scan().unwrap().notes;
    let page = export_note(&vault, &notes, &NoteId::from("Notes/Public")).unwrap();
    assert!(page.contains("<img src=\"data:image/png;base64,"), "{page}");
    assert!(
        page.contains("<span class=\"unlinked\">the other</span>"),
        "no links out of one page"
    );
    assert!(!page.contains("<script") && !page.contains("<link"));
    assert!(!page.contains("password"));
    // ADR 0024: the credit is a generator tag, never visible text.
    assert!(page.contains("<meta name=\"generator\" content=\"Monk by AMOCA Inc.\">"));
}
