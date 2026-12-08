// Client-side search for a site made by `monk publish`. The index is
// `window.MONK_SEARCH` (search-index.js). Results are built with DOM calls
// and textContent: note text is never parsed as HTML.
"use strict";
(function () {
  const pages = window.MONK_SEARCH || [];
  const input = document.getElementById("q");
  const list = document.getElementById("results");
  const count = document.getElementById("count");
  if (!input || !list) return;

  const norm = (s) => s.toLowerCase().normalize("NFD").replace(/[̀-ͯ]/g, "");
  const docs = pages.map((p) => ({ ...p, nt: norm(p.t), ng: p.g.map(norm), nx: norm(p.x) }));

  function score(doc, terms) {
    let total = 0;
    for (const term of terms) {
      let s = 0;
      if (doc.nt.includes(term)) s += doc.nt.startsWith(term) ? 12 : 8;
      if (doc.ng.some((g) => g.includes(term))) s += 4;
      let at = doc.nx.indexOf(term), hits = 0;
      while (at !== -1 && hits < 20) { hits += 1; at = doc.nx.indexOf(term, at + term.length); }
      s += Math.min(hits, 10);
      if (s === 0) return 0; // every term must match
      total += s;
    }
    return total;
  }

  function snippet(doc, term) {
    const at = term ? doc.nx.indexOf(term) : -1;
    if (at === -1) return doc.x.slice(0, 160);
    const from = Math.max(0, at - 60);
    return (from > 0 ? "… " : "") + doc.x.slice(from, from + 180) + " …";
  }

  function run() {
    const terms = norm(input.value).split(/\s+/).filter(Boolean);
    list.replaceChildren();
    if (!terms.length) { count.textContent = pages.length + " notes"; return; }
    const hits = docs.map((d) => [score(d, terms), d]).filter(([s]) => s > 0)
      .sort((a, b) => b[0] - a[0] || a[1].t.localeCompare(b[1].t)).slice(0, 50);
    count.textContent = hits.length === 1 ? "1 note" : hits.length + " notes";
    for (const [, d] of hits) {
      const li = document.createElement("li");
      const a = document.createElement("a");
      a.href = d.u;
      a.textContent = d.t;
      const p = document.createElement("p");
      p.textContent = snippet(d, terms[0]);
      li.append(a, p);
      list.append(li);
    }
  }

  const q = new URLSearchParams(location.search).get("q");
  if (q) input.value = q;
  input.addEventListener("input", () => {
    try { // keeps ?q= for the back button; file:// pages may refuse it
      const url = new URL(location.href);
      if (input.value) url.searchParams.set("q", input.value); else url.searchParams.delete("q");
      history.replaceState(null, "", url);
    } catch (_) { /* search still works */ }
    run();
  });
  run();
})();
