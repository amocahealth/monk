// Physics concepts, plus two mathematical ones this course introduces
// (tensor products, unitary matrices). Maths it only builds on is
// referenced by key alone: `MERGE (:Concept:Entity {key: ...})` with no
// properties, so composing with math-foundations fills those nodes in
// without a conflict.
UNWIND [
  ['wave-function', 'Wave function', 'Physics', 2, 'The state of a quantum system as a complex-valued function or vector.'],
  ['superposition', 'Superposition', 'Physics', 2, 'A linear combination of states is a state.'],
  ['observable', 'Observable', 'Physics', 2, 'A measurable quantity, represented by a Hermitian operator.'],
  ['measurement', 'Measurement and the Born rule', 'Physics', 2, 'Outcomes are eigenvalues; probabilities are squared amplitudes.'],
  ['schrodinger-equation', 'Schrodinger equation', 'Physics', 2, 'How a state evolves in time under a Hamiltonian.'],
  ['commutator', 'Commutator', 'Physics', 2, 'AB - BA: whether two observables can be known together.'],
  ['uncertainty-principle', 'Uncertainty principle', 'Physics', 2, 'A lower bound on the product of two observables\' spreads.'],
  ['pauli-matrices', 'Pauli matrices', 'Physics', 2, 'Three 2x2 Hermitian matrices that generate spin one-half.'],
  ['spin', 'Spin', 'Physics', 2, 'Intrinsic angular momentum; two-level systems.'],
  ['harmonic-oscillator', 'Quantum harmonic oscillator', 'Physics', 2, 'Evenly spaced energy levels from a quadratic potential.'],
  ['ladder-operators', 'Ladder operators', 'Physics', 3, 'Raising and lowering operators that step between energy levels.'],
  ['entanglement', 'Entanglement', 'Physics', 3, 'Joint states that are not products of the parts\' states.'],
  ['qubit', 'Qubit', 'Physics', 3, 'A two-level quantum system used to carry information.'],
  ['quantum-gate', 'Quantum gate', 'Physics', 3, 'A unitary operation on qubits.'],
  ['tensor-product', 'Tensor product', 'Mathematics', 3, 'The space of joint states of two systems.'],
  ['unitary-matrix', 'Unitary matrix', 'Mathematics', 2, 'A matrix whose inverse is its conjugate transpose; preserves inner products.']
] AS c
MERGE (n:Concept:Entity {key: 'concept:' + c[0]})
SET n.kind = 'Concept', n.name = c[1], n.domain = c[2], n.level = c[3], n.description = c[4];

UNWIND [
  ['wave-function', 'complex-number'], ['wave-function', 'hilbert-space'], ['wave-function', 'probability'],
  ['superposition', 'vector-space'], ['superposition', 'wave-function'],
  ['observable', 'hermitian-matrix'], ['observable', 'eigenvalue'],
  ['measurement', 'observable'], ['measurement', 'eigenvalue'], ['measurement', 'probability'], ['measurement', 'expectation'],
  ['schrodinger-equation', 'partial-differential-equation'], ['schrodinger-equation', 'wave-function'], ['schrodinger-equation', 'derivative'],
  ['commutator', 'matrix'], ['commutator', 'observable'],
  ['uncertainty-principle', 'commutator'], ['uncertainty-principle', 'inner-product'],
  ['pauli-matrices', 'hermitian-matrix'], ['pauli-matrices', 'complex-number'],
  ['spin', 'observable'], ['spin', 'pauli-matrices'],
  ['harmonic-oscillator', 'schrodinger-equation'], ['harmonic-oscillator', 'ordinary-differential-equation'],
  ['ladder-operators', 'harmonic-oscillator'], ['ladder-operators', 'commutator'],
  ['tensor-product', 'vector-space'], ['tensor-product', 'linear-map'],
  ['unitary-matrix', 'matrix'], ['unitary-matrix', 'inner-product'],
  ['entanglement', 'superposition'], ['entanglement', 'tensor-product'],
  ['qubit', 'superposition'], ['qubit', 'spin'], ['qubit', 'measurement'],
  ['quantum-gate', 'qubit'], ['quantum-gate', 'unitary-matrix']
] AS r
MERGE (a:Concept:Entity {key: 'concept:' + r[0]})
MERGE (b:Concept:Entity {key: 'concept:' + r[1]})
MERGE (a)-[:REQUIRES]->(b);

MERGE (q:Course {key: 'course:intro-quantum'})
SET q.title = 'Introduction to Quantum Mechanics', q.level = 2, q.credits = 6, q.domain = 'Physics';

// The courses it builds on, by key (math-foundations defines them).
UNWIND ['course:calculus-1', 'course:linear-algebra', 'course:mathematical-methods'] AS k
MATCH (q:Course {key: 'course:intro-quantum'})
MERGE (c:Course {key: k})
MERGE (q)-[:REQUIRES_COURSE]->(c);

UNWIND [
  {module: 'module:qm-foundations', mtitle: 'States and measurement', morder: 1, lessons: [
    {key: 'lesson:qm-01', title: 'Why quantum mechanics', teaches: ['wave-function']},
    {key: 'lesson:qm-02', title: 'States as vectors, superposition', teaches: ['superposition']},
    {key: 'lesson:qm-03', title: 'Observables and measurement', teaches: ['observable', 'measurement']}]},
  {module: 'module:qm-dynamics', mtitle: 'Dynamics', morder: 2, lessons: [
    {key: 'lesson:qm-04', title: 'The Schrodinger equation', teaches: ['schrodinger-equation']},
    {key: 'lesson:qm-05', title: 'Commutators and uncertainty', teaches: ['commutator', 'uncertainty-principle']},
    {key: 'lesson:qm-06', title: 'The harmonic oscillator', teaches: ['harmonic-oscillator', 'ladder-operators']}]},
  {module: 'module:qm-spin', mtitle: 'Spin and two-level systems', morder: 3, lessons: [
    {key: 'lesson:qm-07', title: 'Spin one-half and the Pauli matrices', teaches: ['pauli-matrices', 'spin']}]},
  {module: 'module:qm-information', mtitle: 'Quantum information', morder: 4, lessons: [
    {key: 'lesson:qm-08', title: 'Composite systems and entanglement', teaches: ['tensor-product', 'entanglement']},
    {key: 'lesson:qm-09', title: 'Qubits', teaches: ['qubit']},
    {key: 'lesson:qm-10', title: 'Gates and circuits', teaches: ['unitary-matrix', 'quantum-gate']}]}
] AS m
MATCH (c:Course {key: 'course:intro-quantum'})
MERGE (mod:Module {key: m.module}) SET mod.title = m.mtitle, mod.order = m.morder
MERGE (mod)-[:IN_COURSE]->(c)
WITH mod, m
UNWIND range(0, size(m.lessons) - 1) AS i
WITH mod, m.lessons[i] AS l, i
MERGE (n:Lesson {key: l.key}) SET n.title = l.title, n.order = i + 1, n.minutes = 90, n.status = 'outline'
MERGE (n)-[:IN_MODULE]->(mod)
WITH n, l
UNWIND l.teaches AS t
MATCH (c:Entity {key: 'concept:' + t})
MERGE (n)-[:TEACHES]->(c);

MATCH (l:Lesson)-[:IN_MODULE]->(m:Module)-[:IN_COURSE]->(c:Course {key: 'course:intro-quantum'})
WITH l ORDER BY m.order, l.order
WITH collect(l) AS ls
UNWIND range(0, size(ls) - 2) AS i
WITH ls[i] AS a, ls[i + 1] AS b
MERGE (a)-[:NEXT]->(b);

UNWIND [
  {key: 'objective:qm-03/born', lesson: 'lesson:qm-03', text: 'Compute outcome probabilities of a measurement from a state and an observable\'s eigenvectors.'},
  {key: 'objective:qm-07/spin', lesson: 'lesson:qm-07', text: 'Predict the outcomes of successive spin measurements along different axes.'},
  {key: 'objective:qm-08/bell', lesson: 'lesson:qm-08', text: 'Show that a Bell state cannot be written as a product state.'}
] AS o
MATCH (l:Lesson {key: o.lesson})
MERGE (n:Objective {key: o.key}) SET n.text = o.text
MERGE (l)-[:HAS_OBJECTIVE]->(n);

UNWIND [
  {key: 'exercise:qm-03/1', lesson: 'lesson:qm-03', concept: 'measurement', difficulty: 2,
   prompt: 'A spin is in state (|0> + 2|1>)/sqrt(5). What are the outcome probabilities of measuring Z?'},
  {key: 'exercise:qm-05/1', lesson: 'lesson:qm-05', concept: 'commutator', difficulty: 2,
   prompt: 'Compute the commutator of the Pauli matrices X and Y.'},
  {key: 'exercise:qm-08/1', lesson: 'lesson:qm-08', concept: 'entanglement', difficulty: 3,
   prompt: 'Show that (|00> + |11>)/sqrt(2) is not a product of two single-qubit states.'}
] AS e
MATCH (l:Lesson {key: e.lesson}), (c:Entity {key: 'concept:' + e.concept})
MERGE (n:Exercise {key: e.key}) SET n.prompt = e.prompt, n.difficulty = e.difficulty
MERGE (n)-[:FOR_LESSON]->(l)
MERGE (n)-[:PRACTISES]->(c);
