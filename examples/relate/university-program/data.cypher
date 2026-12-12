// A degree programme: semesters in order, each scheduling courses by key.
// Courses defined elsewhere are referenced by key only; the two this
// programme adds (classical mechanics, quantum information) are defined
// here, with the courses they require.
MERGE (p:Program {key: 'program:bsc-physics'})
SET p.title = 'BSc Physics', p.years = 3, p.credits = 180, p.institution = 'Example University';

UNWIND range(1, 4) AS i
MATCH (p:Program {key: 'program:bsc-physics'})
MERGE (s:Semester {key: 'semester:bsc-physics/' + toString(i)}) SET s.order = i, s.title = 'Semester ' + toString(i)
MERGE (s)-[:IN_PROGRAM]->(p);

MATCH (a:Semester)-[:IN_PROGRAM]->(:Program {key: 'program:bsc-physics'}), (b:Semester)
WHERE b.order = a.order + 1 MERGE (a)-[:PRECEDES]->(b);

UNWIND [
  {key: 'course:classical-mechanics', title: 'Classical Mechanics', level: 1, credits: 6, domain: 'Physics', requires: ['course:calculus-1']},
  {key: 'course:quantum-information', title: 'Quantum Information', level: 3, credits: 6, domain: 'Physics', requires: ['course:intro-quantum', 'course:linear-algebra']}
] AS c
MERGE (n:Course {key: c.key}) SET n.title = c.title, n.level = c.level, n.credits = c.credits, n.domain = c.domain
FOREACH (k IN c.requires | MERGE (r:Course {key: k}) MERGE (n)-[:REQUIRES_COURSE]->(r));

UNWIND [
  ['course:calculus-1', 1], ['course:linear-algebra', 1],
  ['course:classical-mechanics', 2], ['course:mathematical-methods', 2],
  ['course:intro-quantum', 3],
  ['course:quantum-information', 4]
] AS c
MATCH (s:Semester {key: 'semester:bsc-physics/' + toString(c[1])})
MERGE (n:Course {key: c[0]})
MERGE (n)-[:SCHEDULED_IN]->(s);
