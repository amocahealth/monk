// The Lighthouse Archive: an original sample novel, outlined but not yet
// written. A `book` mission seeded with this pack drafts the chapters.

MERGE (b:Book {key: 'book:lighthouse-archive'})
SET b.title = 'The Lighthouse Archive',
    b.logline = 'An archivist sent to catalogue a remote lighthouse finds its logbooks record ships that never sailed, and one that has not sailed yet.',
    b.genre = 'Literary mystery', b.pov = 'Close third, Mara', b.tense = 'Past',
    b.target_words = 85000,
    b.style = 'Spare, sensory prose; salt and weather in every scene; no chapter opens with dialogue.';

// Story-craft, referenced by key: composing with story-craft fills them in.
MERGE (s:Structure {key: 'structure:three-act'})
WITH s MATCH (b:Book {key: 'book:lighthouse-archive'}) MERGE (b)-[:USES_STRUCTURE]->(s);

UNWIND [
  {key: 'part:la-1', title: 'Arrival', order: 1},
  {key: 'part:la-2', title: 'The Logbooks', order: 2},
  {key: 'part:la-3', title: 'Low Tide', order: 3}
] AS p
MATCH (b:Book {key: 'book:lighthouse-archive'})
MERGE (n:Part {key: p.key}) SET n += p
MERGE (n)-[:IN_BOOK]->(b);

UNWIND [
  {key: 'character:mara-vell', name: 'Mara Vell', role: 'protagonist',
   description: 'Archivist, 34, precise and stubborn; came to Saltreach to finish the job her brother left.'},
  {key: 'character:tobias-reyne', name: 'Tobias Reyne', role: 'keeper',
   description: 'Lighthouse keeper, 71; kind, evasive, owes a debt he will not name.'},
  {key: 'character:ines-calder', name: 'Ines Calder', role: 'ally',
   description: 'Harbour pilot who knows every rock of the strait and trusts no logbook.'},
  {key: 'character:the-cartographer', name: 'The Cartographer', role: 'antagonist',
   description: 'An absent mapmaker whose charts keep appearing in the archive, annotated in fresh ink.'},
  {key: 'character:aurel-vell', name: 'Aurel Vell', role: 'absent',
   description: 'Mara\'s brother, the archive\'s previous cataloguer, missing for two years.'}
] AS c
MERGE (n:Character:Entity {key: c.key}) SET n += c, n.kind = 'Character';

UNWIND [
  ['character:tobias-reyne', 'archetype:mentor'],
  ['character:ines-calder', 'archetype:ally'],
  ['character:the-cartographer', 'archetype:shadow'],
  ['character:aurel-vell', 'archetype:herald']
] AS r
MATCH (c:Entity {key: r[0]})
MERGE (a:Entity {key: r[1]})
MERGE (c)-[:PLAYS]->(a);

UNWIND [
  {key: 'place:saltreach', name: 'Saltreach Island', description: 'A cliffed island in a cold strait, cut off at spring tides.'},
  {key: 'place:the-lighthouse', name: 'The Lighthouse', description: 'Granite tower, 1871; the archive fills its lower three floors.'},
  {key: 'place:drowned-library', name: 'The Drowned Library', description: 'A flooded cellar of older logbooks, reachable only at the lowest tides.'},
  {key: 'place:kettle-quay', name: 'Kettle Quay', description: 'The island\'s one harbour and the pub that overlooks it.'}
] AS p
MERGE (n:Place:Entity {key: p.key}) SET n += p, n.kind = 'Place';

UNWIND [
  {key: 'thread:la/missing-ships', name: 'The ships that never sailed'},
  {key: 'thread:la/keepers-debt', name: 'What Tobias owes'},
  {key: 'thread:la/aurel', name: 'Where Aurel went'}
] AS t
MERGE (n:Thread {key: t.key}) SET n += t;

// The chapter outline: order, part, point of view, the beat each hits, who
// is in it and where, and which threads it sets up or pays off.
UNWIND [
  {key: 'chapter:la-01', order: 1, part: 'part:la-1', title: 'The Crossing', beat: 'setup',
   summary: 'Mara crosses to Saltreach in a storm with Ines at the helm; first sight of the lighthouse.',
   cast: ['character:mara-vell', 'character:ines-calder'], at: ['place:kettle-quay'], sets: ['thread:la/aurel'], pays: []},
  {key: 'chapter:la-02', order: 2, part: 'part:la-1', title: 'Three Floors of Paper', beat: 'setup',
   summary: 'Tobias shows Mara the archive; she finds her brother\'s handwriting on the index cards.',
   cast: ['character:mara-vell', 'character:tobias-reyne'], at: ['place:the-lighthouse'], sets: ['thread:la/keepers-debt'], pays: []},
  {key: 'chapter:la-03', order: 3, part: 'part:la-1', title: 'The Wren\'s Entry', beat: 'inciting-incident',
   summary: 'A logbook records Ines\'s boat, the Wren, wrecked on a date three weeks in the future.',
   cast: ['character:mara-vell'], at: ['place:the-lighthouse'], sets: ['thread:la/missing-ships'], pays: []},
  {key: 'chapter:la-04', order: 4, part: 'part:la-2', title: 'Fresh Ink', beat: 'first-turn',
   summary: 'Mara finds a chart annotated that morning, signed with the Cartographer\'s mark; she decides to stay past the last ferry.',
   cast: ['character:mara-vell', 'character:the-cartographer'], at: ['place:the-lighthouse'], sets: [], pays: []},
  {key: 'chapter:la-05', order: 5, part: 'part:la-2', title: 'Spring Tide', beat: 'midpoint',
   summary: 'At the lowest tide Mara and Ines enter the Drowned Library and find Aurel\'s satchel, dry.',
   cast: ['character:mara-vell', 'character:ines-calder'], at: ['place:drowned-library'], sets: [], pays: ['thread:la/aurel']},
  {key: 'chapter:la-06', order: 6, part: 'part:la-2', title: 'The Keeper\'s Ledger', beat: 'midpoint',
   summary: 'Tobias admits the light went dark one new moon thirty years ago, and a ship was lost.',
   cast: ['character:mara-vell', 'character:tobias-reyne'], at: ['place:the-lighthouse'], sets: [], pays: ['thread:la/keepers-debt']},
  {key: 'chapter:la-07', order: 7, part: 'part:la-3', title: 'No Light Tonight', beat: 'crisis',
   summary: 'On the new moon the lamp fails again; the Wren is out in the strait.',
   cast: ['character:mara-vell', 'character:tobias-reyne', 'character:ines-calder'], at: ['place:the-lighthouse'], sets: [], pays: []},
  {key: 'chapter:la-08', order: 8, part: 'part:la-3', title: 'Hand on the Glass', beat: 'climax',
   summary: 'Mara lights the lamp by hand, burning her palm again, and reads the Cartographer\'s last chart aloud.',
   cast: ['character:mara-vell', 'character:the-cartographer'], at: ['place:the-lighthouse'], sets: [], pays: ['thread:la/missing-ships']},
  {key: 'chapter:la-09', order: 9, part: 'part:la-3', title: 'Catalogue', beat: 'climax',
   summary: 'Morning: the Wren comes in; the future entries are blank. Mara begins a new index card in her own hand.',
   cast: ['character:mara-vell', 'character:ines-calder', 'character:tobias-reyne'], at: ['place:kettle-quay'], sets: [], pays: []}
] AS c
MATCH (p:Part {key: c.part})
MERGE (n:Chapter {key: c.key})
SET n.order = c.order, n.title = c.title, n.summary = c.summary, n.status = 'outline', n.pov = 'Mara'
MERGE (n)-[:IN_PART]->(p)
MERGE (beat:Beat {key: 'beat:three-act/' + c.beat})
MERGE (n)-[:HITS]->(beat)
FOREACH (k IN c.cast | MERGE (e:Entity {key: k}) MERGE (n)-[:FEATURES]->(e))
FOREACH (k IN c.at | MERGE (e:Entity {key: k}) MERGE (n)-[:SET_IN]->(e))
FOREACH (k IN c.sets | MERGE (t:Thread {key: k}) MERGE (n)-[:SETS_UP]->(t))
FOREACH (k IN c.pays | MERGE (t:Thread {key: k}) MERGE (n)-[:PAYS_OFF]->(t));

MATCH (a:Chapter), (b:Chapter) WHERE b.order = a.order + 1 MERGE (a)-[:NEXT]->(b);

// Continuity facts: what every chapter must agree with.
UNWIND [
  {key: 'fact:la/mara-scar', text: 'Mara has a burn scar across her left palm from the fire that closed her old archive.', about: ['character:mara-vell']},
  {key: 'fact:la/tobias-years', text: 'Tobias has kept the light for 31 years and never left the island in that time.', about: ['character:tobias-reyne']},
  {key: 'fact:la/new-moon', text: 'The lamp is never lit on the night of the new moon; Tobias will not say why until chapter 6.', about: ['place:the-lighthouse', 'character:tobias-reyne']},
  {key: 'fact:la/wren', text: 'Ines\'s boat is the Wren, a blue-hulled pilot cutter with a cracked bowsprit.', about: ['character:ines-calder']},
  {key: 'fact:la/aurel-hand', text: 'Aurel writes in green ink and crosses his sevens.', about: ['character:aurel-vell']},
  {key: 'fact:la/tide', text: 'The Drowned Library is reachable only at spring low tide, for about forty minutes.', about: ['place:drowned-library']}
] AS f
MERGE (n:Fact {key: f.key}) SET n.text = f.text, n.status = 'active'
FOREACH (k IN f.about | MERGE (e:Entity {key: k}) MERGE (n)-[:ABOUT]->(e));
