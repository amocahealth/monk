// Concepts are `:Concept:Entity` nodes keyed `concept:<slug>`. Other packs
// (quantum-physics, a mission's own memory) point at these keys, and
// composing merges them into one node.
UNWIND [
  ['set', 'Set', 1, 'A collection of distinct objects; membership, subsets, union and intersection.'],
  ['function', 'Function', 1, 'A rule assigning each element of one set exactly one element of another.'],
  ['real-number', 'Real number', 1, 'The complete ordered field: limits of rational sequences.'],
  ['complex-number', 'Complex number', 1, 'Numbers a + bi with i squared equal to -1; modulus, argument, conjugate.'],
  ['sequence', 'Sequence', 1, 'A function from the natural numbers; convergence and bounds.'],
  ['limit', 'Limit', 1, 'The value a function or sequence approaches; the epsilon-delta definition.'],
  ['continuity', 'Continuity', 1, 'Functions whose limits equal their values.'],
  ['derivative', 'Derivative', 1, 'The instantaneous rate of change; the limit of difference quotients.'],
  ['integral', 'Integral', 1, 'Accumulation and area, as a limit of Riemann sums.'],
  ['fundamental-theorem-of-calculus', 'Fundamental theorem of calculus', 1, 'Differentiation and integration undo each other.'],
  ['taylor-series', 'Taylor series', 2, 'A function written as a power series from its derivatives at a point.'],
  ['vector', 'Vector', 1, 'An element of a vector space; in coordinates, a list of numbers.'],
  ['vector-space', 'Vector space', 1, 'A set closed under addition and scalar multiplication.'],
  ['linear-map', 'Linear map', 1, 'A function between vector spaces that preserves sums and scalar multiples.'],
  ['matrix', 'Matrix', 1, 'A rectangular array of numbers representing a linear map in a basis.'],
  ['determinant', 'Determinant', 1, 'The volume scaling factor of a square matrix; zero exactly when it is singular.'],
  ['eigenvalue', 'Eigenvalues and eigenvectors', 2, 'Directions a linear map only stretches, and by how much.'],
  ['inner-product', 'Inner product', 2, 'A way to measure lengths and angles in a vector space.'],
  ['orthonormal-basis', 'Orthonormal basis', 2, 'A basis of unit vectors at right angles; Gram-Schmidt.'],
  ['hermitian-matrix', 'Hermitian matrix', 2, 'A complex matrix equal to its conjugate transpose; real eigenvalues.'],
  ['hilbert-space', 'Hilbert space', 3, 'A complete inner product space, possibly of infinite dimension.'],
  ['ordinary-differential-equation', 'Ordinary differential equation', 2, 'An equation relating a function of one variable and its derivatives.'],
  ['partial-differential-equation', 'Partial differential equation', 3, 'An equation in the partial derivatives of a function of several variables.'],
  ['fourier-series', 'Fourier series', 2, 'A periodic function as a sum of sines and cosines.'],
  ['fourier-transform', 'Fourier transform', 3, 'A function decomposed into its frequencies.'],
  ['probability', 'Probability', 1, 'Measures of likelihood on a sample space; the Kolmogorov axioms.'],
  ['random-variable', 'Random variable', 2, 'A function from outcomes to numbers; its distribution.'],
  ['expectation', 'Expectation', 2, 'The probability-weighted average of a random variable.']
] AS c
MERGE (n:Concept:Entity {key: 'concept:' + c[0]})
SET n.kind = 'Concept', n.name = c[1], n.level = c[2], n.description = c[3], n.domain = 'Mathematics';

// What each concept needs first (a REQUIRES b: learn b before a).
UNWIND [
  ['function', 'set'], ['real-number', 'set'], ['complex-number', 'real-number'],
  ['sequence', 'function'], ['sequence', 'real-number'], ['limit', 'sequence'],
  ['continuity', 'limit'], ['continuity', 'function'], ['derivative', 'limit'], ['derivative', 'continuity'],
  ['integral', 'limit'], ['fundamental-theorem-of-calculus', 'derivative'], ['fundamental-theorem-of-calculus', 'integral'],
  ['taylor-series', 'derivative'], ['taylor-series', 'sequence'],
  ['vector', 'real-number'], ['vector-space', 'vector'], ['vector-space', 'set'],
  ['linear-map', 'vector-space'], ['linear-map', 'function'], ['matrix', 'linear-map'],
  ['determinant', 'matrix'], ['eigenvalue', 'matrix'], ['eigenvalue', 'determinant'], ['eigenvalue', 'complex-number'],
  ['inner-product', 'vector-space'], ['orthonormal-basis', 'inner-product'],
  ['hermitian-matrix', 'matrix'], ['hermitian-matrix', 'complex-number'], ['hermitian-matrix', 'inner-product'],
  ['hilbert-space', 'inner-product'], ['hilbert-space', 'limit'], ['hilbert-space', 'orthonormal-basis'],
  ['ordinary-differential-equation', 'derivative'], ['ordinary-differential-equation', 'function'],
  ['partial-differential-equation', 'ordinary-differential-equation'],
  ['fourier-series', 'integral'], ['fourier-series', 'complex-number'], ['fourier-series', 'orthonormal-basis'],
  ['fourier-transform', 'fourier-series'], ['fourier-transform', 'integral'],
  ['probability', 'set'], ['random-variable', 'probability'], ['random-variable', 'function'],
  ['expectation', 'random-variable'], ['expectation', 'integral']
] AS r
MATCH (a:Entity {key: 'concept:' + r[0]}), (b:Entity {key: 'concept:' + r[1]})
MERGE (a)-[:REQUIRES]->(b);

UNWIND [
  {key: 'course:calculus-1', title: 'Calculus I', level: 1, credits: 6, domain: 'Mathematics'},
  {key: 'course:linear-algebra', title: 'Linear Algebra', level: 1, credits: 6, domain: 'Mathematics'},
  {key: 'course:mathematical-methods', title: 'Mathematical Methods for Physics', level: 2, credits: 6, domain: 'Mathematics'}
] AS c
MERGE (n:Course {key: c.key}) SET n += c;

MATCH (a:Course {key: 'course:mathematical-methods'}), (b:Course {key: 'course:calculus-1'}), (c:Course {key: 'course:linear-algebra'})
MERGE (a)-[:REQUIRES_COURSE]->(b)
MERGE (a)-[:REQUIRES_COURSE]->(c);

// Modules and lessons. Each lesson teaches concepts; `minutes` is contact time.
UNWIND [
  {course: 'course:calculus-1', module: 'module:calc1-limits', mtitle: 'Limits and continuity', morder: 1, lessons: [
    {key: 'lesson:calc1-01', title: 'Numbers, sets and functions', teaches: ['set', 'function', 'real-number']},
    {key: 'lesson:calc1-02', title: 'Sequences and their limits', teaches: ['sequence', 'limit']},
    {key: 'lesson:calc1-03', title: 'Continuous functions', teaches: ['continuity']}]},
  {course: 'course:calculus-1', module: 'module:calc1-differential', mtitle: 'Differential and integral calculus', morder: 2, lessons: [
    {key: 'lesson:calc1-04', title: 'The derivative', teaches: ['derivative']},
    {key: 'lesson:calc1-05', title: 'The Riemann integral', teaches: ['integral']},
    {key: 'lesson:calc1-06', title: 'The fundamental theorem', teaches: ['fundamental-theorem-of-calculus']},
    {key: 'lesson:calc1-07', title: 'Taylor series', teaches: ['taylor-series']}]},
  {course: 'course:linear-algebra', module: 'module:la-spaces', mtitle: 'Vector spaces and maps', morder: 1, lessons: [
    {key: 'lesson:la-01', title: 'Vectors and vector spaces', teaches: ['vector', 'vector-space']},
    {key: 'lesson:la-02', title: 'Linear maps and matrices', teaches: ['linear-map', 'matrix']},
    {key: 'lesson:la-03', title: 'Determinants', teaches: ['determinant']},
    {key: 'lesson:la-04', title: 'Complex numbers for linear algebra', teaches: ['complex-number']}]},
  {course: 'course:linear-algebra', module: 'module:la-spectral', mtitle: 'Geometry and spectra', morder: 2, lessons: [
    {key: 'lesson:la-05', title: 'Eigenvalues and eigenvectors', teaches: ['eigenvalue']},
    {key: 'lesson:la-06', title: 'Inner products and orthonormal bases', teaches: ['inner-product', 'orthonormal-basis']},
    {key: 'lesson:la-07', title: 'Hermitian matrices and the spectral theorem', teaches: ['hermitian-matrix']}]},
  {course: 'course:mathematical-methods', module: 'module:mm-equations', mtitle: 'Differential equations', morder: 1, lessons: [
    {key: 'lesson:mm-01', title: 'First- and second-order ODEs', teaches: ['ordinary-differential-equation']},
    {key: 'lesson:mm-02', title: 'Separation of variables for PDEs', teaches: ['partial-differential-equation']}]},
  {course: 'course:mathematical-methods', module: 'module:mm-analysis', mtitle: 'Fourier analysis and Hilbert spaces', morder: 2, lessons: [
    {key: 'lesson:mm-03', title: 'Fourier series', teaches: ['fourier-series']},
    {key: 'lesson:mm-04', title: 'The Fourier transform', teaches: ['fourier-transform']},
    {key: 'lesson:mm-05', title: 'Function spaces and Hilbert spaces', teaches: ['hilbert-space']}]}
] AS m
MATCH (c:Course {key: m.course})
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

// Lessons in teaching order within each course.
MATCH (l:Lesson)-[:IN_MODULE]->(m:Module)-[:IN_COURSE]->(c:Course)
WITH c, l ORDER BY m.order, l.order
WITH c, collect(l) AS ls
UNWIND range(0, size(ls) - 2) AS i
WITH ls[i] AS a, ls[i + 1] AS b
MERGE (a)-[:NEXT]->(b);

// A few objectives and exercises, as the shape a curriculum mission fills in.
UNWIND [
  {key: 'objective:calc1-04/define', lesson: 'lesson:calc1-04', text: 'State the derivative as a limit and compute it from the definition for polynomials.'},
  {key: 'objective:la-05/compute', lesson: 'lesson:la-05', text: 'Find the eigenvalues and eigenvectors of a 2x2 and a 3x3 matrix by hand.'},
  {key: 'objective:la-07/spectral', lesson: 'lesson:la-07', text: 'Explain why a Hermitian matrix has real eigenvalues and orthogonal eigenvectors.'},
  {key: 'objective:mm-05/complete', lesson: 'lesson:mm-05', text: 'Say what completeness adds to an inner product space, with an example that lacks it.'}
] AS o
MATCH (l:Lesson {key: o.lesson})
MERGE (n:Objective {key: o.key}) SET n.text = o.text
MERGE (l)-[:HAS_OBJECTIVE]->(n);

UNWIND [
  {key: 'exercise:calc1-04/1', lesson: 'lesson:calc1-04', concept: 'derivative', difficulty: 1,
   prompt: 'Use the definition to differentiate f(x) = x^3 - 2x at x = 1.'},
  {key: 'exercise:la-05/1', lesson: 'lesson:la-05', concept: 'eigenvalue', difficulty: 2,
   prompt: 'Find the eigenvalues of [[2, 1], [1, 2]] and an eigenvector for each.'},
  {key: 'exercise:la-07/1', lesson: 'lesson:la-07', concept: 'hermitian-matrix', difficulty: 2,
   prompt: 'Show that [[1, i], [-i, 1]] is Hermitian and find its eigenvalues.'},
  {key: 'exercise:mm-03/1', lesson: 'lesson:mm-03', concept: 'fourier-series', difficulty: 3,
   prompt: 'Find the Fourier series of the square wave of period 2 pi.'}
] AS e
MATCH (l:Lesson {key: e.lesson}), (c:Entity {key: 'concept:' + e.concept})
MERGE (n:Exercise {key: e.key}) SET n.prompt = e.prompt, n.difficulty = e.difficulty
MERGE (n)-[:FOR_LESSON]->(l)
MERGE (n)-[:PRACTISES]->(c);
