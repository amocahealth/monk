// Night Ferry: an original sample short film (about 12 minutes), broken
// into scenes. A `screenplay` mission seeded with this pack writes them.

MERGE (f:Film {key: 'film:night-ferry'})
SET f.title = 'Night Ferry', f.format = 'Short', f.runtime_minutes = 12,
    f.logline = 'On the last crossing of the night, a ferry deckhand must decide whether to report a stowaway girl who says she is going to visit her mother\'s grave.',
    f.style = 'Few words, long looks; the engine is always audible; one location per scene.';

MERGE (s:Structure {key: 'structure:three-act'})
WITH s MATCH (f:Film {key: 'film:night-ferry'}) MERGE (f)-[:USES_STRUCTURE]->(s);

UNWIND [
  {key: 'act:nf-1', name: 'Act one: the stowaway', order: 1},
  {key: 'act:nf-2', name: 'Act two: the crossing', order: 2},
  {key: 'act:nf-3', name: 'Act three: the landing', order: 3}
] AS a
MATCH (f:Film {key: 'film:night-ferry'})
MERGE (n:Act {key: a.key}) SET n += a
MERGE (n)-[:IN_FILM]->(f);

UNWIND [
  {key: 'character:dov', name: 'Dov', description: 'Deckhand, 50s; counts everything; three months from his pension.'},
  {key: 'character:pia', name: 'Pia', description: 'Eleven; a school backpack and a bunch of supermarket lilies.'},
  {key: 'character:captain-hallam', name: 'Captain Hallam', description: 'Runs the ferry by the book; was kind once.'}
] AS c
MERGE (n:Character:Entity {key: c.key}) SET n += c, n.kind = 'Character';

UNWIND [['character:captain-hallam', 'archetype:threshold-guardian'], ['character:pia', 'archetype:herald']] AS r
MATCH (c:Entity {key: r[0]})
MERGE (a:Entity {key: r[1]})
MERGE (c)-[:PLAYS]->(a);

UNWIND [
  {key: 'location:ferry-deck', name: 'Ferry deck', description: 'Open car deck, rain, sodium lights.'},
  {key: 'location:engine-room', name: 'Engine room', description: 'Hot, deafening, the one place no one checks.'},
  {key: 'location:wheelhouse', name: 'Wheelhouse', description: 'Dim instruments, a radio, Hallam\'s thermos.'},
  {key: 'location:far-landing', name: 'The far landing', description: 'A ramp, a bus shelter, a hill with a churchyard.'}
] AS l
MERGE (n:Location:Entity {key: l.key}) SET n += l, n.kind = 'Location';

UNWIND [
  {key: 'scene:nf-01', order: 1, act: 'act:nf-1', heading: 'EXT. FERRY DECK - NIGHT', beat: 'setup', at: 'location:ferry-deck',
   cast: ['character:dov'], summary: 'Dov counts cars aboard: eleven. The tally sheet says ten.'},
  {key: 'scene:nf-02', order: 2, act: 'act:nf-1', heading: 'INT. ENGINE ROOM - NIGHT', beat: 'inciting-incident', at: 'location:engine-room',
   cast: ['character:dov', 'character:pia'], summary: 'Behind the generator Dov finds Pia, lilies held like a weapon.'},
  {key: 'scene:nf-03', order: 3, act: 'act:nf-1', heading: 'INT. WHEELHOUSE - NIGHT', beat: 'first-turn', at: 'location:wheelhouse',
   cast: ['character:dov', 'character:captain-hallam'], summary: 'Hallam asks about the count. Dov says ten.'},
  {key: 'scene:nf-04', order: 4, act: 'act:nf-2', heading: 'INT. ENGINE ROOM - NIGHT', beat: 'midpoint', at: 'location:engine-room',
   cast: ['character:dov', 'character:pia'], summary: 'Pia shows him the address. Dov knows the churchyard: his wife is there too.'},
  {key: 'scene:nf-05', order: 5, act: 'act:nf-2', heading: 'EXT. FERRY DECK - NIGHT', beat: 'crisis', at: 'location:ferry-deck',
   cast: ['character:dov', 'character:captain-hallam', 'character:pia'], summary: 'Hallam walks the deck with a torch, checking every car.'},
  {key: 'scene:nf-06', order: 6, act: 'act:nf-3', heading: 'INT. WHEELHOUSE - NIGHT', beat: 'climax', at: 'location:wheelhouse',
   cast: ['character:dov', 'character:captain-hallam'], summary: 'Dov signs the tally for eleven, and tells Hallam why.'},
  {key: 'scene:nf-07', order: 7, act: 'act:nf-3', heading: 'EXT. THE FAR LANDING - DAWN', beat: 'resolution', at: 'location:far-landing',
   cast: ['character:dov', 'character:pia'], summary: 'Dov walks Pia up the hill. He carries the lilies.'}
] AS s
MATCH (a:Act {key: s.act})
MERGE (n:Scene {key: s.key})
SET n.order = s.order, n.heading = s.heading, n.summary = s.summary, n.status = 'outline'
MERGE (n)-[:IN_ACT]->(a)
MERGE (beat:Beat {key: 'beat:three-act/' + s.beat})
MERGE (n)-[:HITS]->(beat)
MERGE (loc:Entity {key: s.at})
MERGE (n)-[:AT]->(loc)
FOREACH (k IN s.cast | MERGE (e:Entity {key: k}) MERGE (n)-[:FEATURES]->(e));

MATCH (a:Scene), (b:Scene) WHERE b.order = a.order + 1 MERGE (a)-[:NEXT]->(b);

UNWIND [
  {key: 'fact:nf/count', text: 'The tally sheet always lists cars, never passengers; Dov has signed it for 22 years.', about: ['character:dov']},
  {key: 'fact:nf/lilies', text: 'Pia\'s lilies are white, still in their supermarket wrap, price sticker on.', about: ['character:pia']}
] AS f
MERGE (n:Fact {key: f.key}) SET n.text = f.text, n.status = 'active'
FOREACH (k IN f.about | MERGE (e:Entity {key: k}) MERGE (n)-[:ABOUT]->(e));
