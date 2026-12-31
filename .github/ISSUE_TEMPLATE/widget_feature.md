---
name: Widget feature
about: A new primitive, painter, controller or layout helper, or a new child kind on an existing host widget
title: ""
labels: []
---

## What's needed

<!-- The capability, who needs it, and which backend(s) it targets (see
     CLAUDE.md "One backend per issue"). -->

## Mechanism check

Before filing: find the closest existing primitive, painter, controller or
layout helper and read its source/doc comments (or run `graphify explain
"<primitive>"` / `graphify query`) for the capability this feature needs.

Is this the Nth instance of one missing mechanism? What general alternative
was considered (hosting an existing widget through its own
`Primitive`/`Interactive` impl, extending a shared layout helper, adding a
hook to an existing painter) instead of a one-off child-kind variant or a
parallel copy?

<!-- Answer above. Leaving this section empty keeps the issue labelled
     `coord:no-autoqueue` until it's filled in. -->

## Files

<!-- The file(s) this issue expects to touch. -->
