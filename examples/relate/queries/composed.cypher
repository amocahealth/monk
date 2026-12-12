// Queries that answer only once the packs are composed:
//
//   monk pack compose story-craft.rl novel.rl screenplay.rl \
//     math-foundations.rl quantum-physics.rl university-program.rl \
//     -o all.rl --apply
//   relate query --database all.rl --read-only < queries/composed.cypher
//
// Each one reads across at least two packs. Every query returns rows on
// that composition (a test in crates/monk-graph/tests/pack.rs checks it).

// 1. The shortest prerequisite chain from qubit back to sets: quantum-physics
//    concepts, then math-foundations ones, in one path.
MATCH p = (:Concept {key: 'concept:qubit'})-[:REQUIRES*]->(:Concept {key: 'concept:set'})
RETURN [n IN nodes(p) | n.name] AS chain, length(p) AS steps
ORDER BY steps LIMIT 1;

// 2. The maths lessons a student needs before quantum lesson 3 (observables
//    and measurement), with the course that teaches each.
MATCH (:Lesson {key: 'lesson:qm-03'})-[:TEACHES]->(:Concept)-[:REQUIRES*1..]->(c:Concept)
      <-[:TEACHES]-(l:Lesson)-[:IN_MODULE]->(:Module)-[:IN_COURSE]->(course:Course)
WHERE c.domain = 'Mathematics'
RETURN DISTINCT course.title AS course, l.title AS lesson, c.name AS concept
ORDER BY course, lesson;

// 3. Gaps: concepts the quantum course relies on that no lesson in any
//    pack teaches. A curriculum mission is the way to fill them.
MATCH (:Course {key: 'course:intro-quantum'})<-[:IN_COURSE]-(:Module)<-[:IN_MODULE]-(:Lesson)
      -[:TEACHES]->(:Concept)-[:REQUIRES*1..]->(c:Concept)
WHERE NOT EXISTS { (:Lesson)-[:TEACHES]->(c) }
RETURN DISTINCT c.key AS concept, c.name AS name
ORDER BY concept;

// 4. The programme, semester by semester, with courses from three packs.
MATCH (s:Semester)-[:IN_PROGRAM]->(:Program {key: 'program:bsc-physics'})
OPTIONAL MATCH (c:Course)-[:SCHEDULED_IN]->(s)
RETURN s.order AS semester, collect(c.title) AS courses
ORDER BY semester;

// 5. Courses whose prerequisites are scheduled in the same or a later
//    semester. Expect none; the row count is returned so it always answers.
OPTIONAL MATCH (c:Course)-[:REQUIRES_COURSE]->(pre:Course),
      (c)-[:SCHEDULED_IN]->(s1:Semester), (pre)-[:SCHEDULED_IN]->(s2:Semester)
WHERE s2.order >= s1.order
RETURN count(c) AS out_of_order;

// 6. Continuity: everything established about Mara, for the novel's writers.
MATCH (f:Fact)-[:ABOUT]->(:Character {key: 'character:mara-vell'})
RETURN f.key AS fact, f.text AS text
ORDER BY fact;

// 7. Beats of the three-act structure (story-craft) that no chapter of the
//    novel hits yet: where the outline is thin.
MATCH (:Structure {key: 'structure:three-act'})-[:HAS_BEAT]->(b:Beat)
WHERE NOT EXISTS { (:Chapter)-[:HITS]->(b) }
RETURN b.name AS beat, b.order AS position
ORDER BY position;

// 8. Archetypes (story-craft) as cast in the novel and the film.
MATCH (c:Character)-[:PLAYS]->(a:Archetype)
RETURN a.name AS archetype, collect(c.name) AS characters
ORDER BY archetype;

// 9. Provenance: nodes that more than one pack contributed to.
MATCH (n) WHERE NOT n:Pack AND size(n.packs) > 1
RETURN n.key AS key, n.packs AS packs
ORDER BY key LIMIT 25;
