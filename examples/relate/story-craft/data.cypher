// Three structures, each a chain of beats. `at` is where a beat usually
// falls, as a fraction of the whole story.
UNWIND [
  {key: 'structure:three-act', name: 'Three-act structure',
   description: 'Setup, confrontation and resolution, turned by two plot points.'},
  {key: 'structure:heros-journey', name: 'Hero\'s journey',
   description: 'A departure, an initiation through trials, and a return changed.'},
  {key: 'structure:kishotenketsu', name: 'Kishotenketsu',
   description: 'Introduction, development, twist and reconciliation, without central conflict.'}
] AS s
MERGE (n:Structure {key: s.key}) SET n += s;

UNWIND [
  ['structure:three-act', 'setup', 'Setup', 0.0, 'The ordinary world, the protagonist and what they want.'],
  ['structure:three-act', 'inciting-incident', 'Inciting incident', 0.12, 'Something disturbs the ordinary world.'],
  ['structure:three-act', 'first-turn', 'First plot point', 0.25, 'The protagonist commits; there is no going back.'],
  ['structure:three-act', 'midpoint', 'Midpoint', 0.5, 'A reversal or revelation raises the stakes.'],
  ['structure:three-act', 'crisis', 'Crisis', 0.75, 'The plan fails; the lowest point.'],
  ['structure:three-act', 'climax', 'Climax', 0.9, 'The decisive confrontation.'],
  ['structure:three-act', 'resolution', 'Resolution', 1.0, 'The new normal, and what it cost.'],
  ['structure:heros-journey', 'ordinary-world', 'Ordinary world', 0.0, 'Home, before the adventure.'],
  ['structure:heros-journey', 'call', 'Call to adventure', 0.1, 'A challenge or summons arrives.'],
  ['structure:heros-journey', 'refusal', 'Refusal', 0.15, 'Fear or duty holds the hero back.'],
  ['structure:heros-journey', 'mentor', 'Meeting the mentor', 0.2, 'Advice, a gift or training.'],
  ['structure:heros-journey', 'threshold', 'Crossing the threshold', 0.25, 'Into the unfamiliar world.'],
  ['structure:heros-journey', 'trials', 'Trials, allies and enemies', 0.4, 'The rules of the new world are learned.'],
  ['structure:heros-journey', 'ordeal', 'The ordeal', 0.6, 'A brush with death, literal or not.'],
  ['structure:heros-journey', 'reward', 'The reward', 0.7, 'What was sought is seized.'],
  ['structure:heros-journey', 'road-back', 'The road back', 0.8, 'Consequences follow the hero home.'],
  ['structure:heros-journey', 'return', 'Return with the elixir', 1.0, 'Home again, changed, with something to give.'],
  ['structure:kishotenketsu', 'ki', 'Ki: introduction', 0.0, 'Characters and setting.'],
  ['structure:kishotenketsu', 'sho', 'Sho: development', 0.25, 'The situation deepens without conflict.'],
  ['structure:kishotenketsu', 'ten', 'Ten: twist', 0.5, 'An unexpected turn recasts what came before.'],
  ['structure:kishotenketsu', 'ketsu', 'Ketsu: reconciliation', 0.75, 'The parts are brought together.']
] AS b
MATCH (s:Structure {key: b[0]})
MERGE (n:Beat {key: 'beat:' + substring(b[0], 10) + '/' + b[1]})
SET n.name = b[2], n.at = b[3], n.description = b[4]
MERGE (s)-[:HAS_BEAT]->(n);

// Beats in order within each structure.
MATCH (s:Structure)-[:HAS_BEAT]->(b:Beat)
WITH s, b ORDER BY b.at
WITH s, collect(b) AS beats
UNWIND range(0, size(beats) - 2) AS i
WITH beats[i] AS a, beats[i + 1] AS b
MERGE (a)-[:NEXT]->(b);

MATCH (s:Structure)-[:HAS_BEAT]->(b:Beat)
WITH s, b ORDER BY b.at
WITH s, collect(b) AS beats
UNWIND range(0, size(beats) - 1) AS i
WITH beats[i] AS b, i
SET b.order = i + 1;

// Character archetypes: roles a character plays, not who they are.
UNWIND [
  ['mentor', 'Mentor', 'Prepares the hero; often leaves before the end.'],
  ['herald', 'Herald', 'Brings the call to change.'],
  ['threshold-guardian', 'Threshold guardian', 'Tests whether the hero is ready.'],
  ['shapeshifter', 'Shapeshifter', 'Loyalties or nature in doubt.'],
  ['trickster', 'Trickster', 'Mischief that punctures the status quo.'],
  ['shadow', 'Shadow', 'The opposing force; the hero\'s dark mirror.'],
  ['ally', 'Ally', 'Companion, conscience or comic relief.']
] AS a
MERGE (n:Archetype:Entity {key: 'archetype:' + a[0]})
SET n.kind = 'Archetype', n.name = a[1], n.description = a[2];
