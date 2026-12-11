---
type: Concept
definition: Each training step shrinks every weight toward zero in proportion to its size.
fields:
  - "[[Machine learning]]"
sources:
  - "[[A Simple Weight Decay Can Improve Generalization]]"
---
# Weight decay

Each training step shrinks every weight toward zero in proportion to its
size. Shrinking every weight keeps the network's capacity in bounds, and
only the connections the data keeps strengthening stay strong: the network
generalises instead of overfitting.
