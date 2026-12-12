# Research vault

An example of Monk's research model (docs/research.md): sources, claims,
evidence, questions, hypotheses, concepts and fields, as ordinary notes.
It opens in Obsidian, and `pandoc --citeproc --bibliography library.bib`
builds its citations.

- **Library**: eight papers imported from `library.bib`
  (`monk import bib library.bib --apply`). `more.bib` adds two more and
  fills an abstract: try `monk import bib more.bib`.
- **Claims and evidence**: [[Sleep consolidates declarative memory]] is well
  supported; [[REM sleep is necessary for memory consolidation]] is marked
  high confidence but its evidence leans against it; the
  [[REM consolidation hypothesis]] is marked supported against stronger
  opposition. `monk contradictions` finds both.
- **Questions**: [[Why do we sleep]] has answers;
  [[Does dream content matter for memory]] has none yet.
- **Bridges**: [[Synaptic downscaling]] (neuroscience) and [[Weight decay]]
  (machine learning) describe the same move; so do [[Memory replay]] and
  [[Experience replay]]. `monk bridges` proposes them.

Reading notes cite with Pandoc's syntax: see [[Reading notes on sleep and memory]].
