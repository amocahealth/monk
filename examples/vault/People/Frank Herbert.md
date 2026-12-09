---
type: Person
born: 1920-10-08
website: https://en.wikipedia.org/wiki/Frank_Herbert
---
# Frank Herbert

Wrote [[Dune]].

## Books

```base
filters:
  and:
    - 'type == "Book"'
    - author == this
views:
  - type: table
    name: By this author
    order: [file.name, status, rating]
```
