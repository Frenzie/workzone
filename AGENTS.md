# Workshop

A text-mode office suite for the terminal (word processor, spreadsheet, database) in the style of a 1989 integrated package.
`MECHANICS.md` records the rules and values measured from the original.

## Build and test

* `cargo build` and `cargo test --workspace`.
* `cargo run -- --screenshot shots/now.png [--keys "<script>"] [--size 80x25] [files]` draws without a terminal and saves a picture, or plain text if the name ends in `.txt`.

## Commits

Maintainers review every changed line, so the best commit is the smallest diff that solves the problem.

* Change only the lines needed for the task at hand: one topic per commit, in small, working increments.
* Do not refactor, rename, reformat, reorder, or fix unrelated issues in passing: mention them to the maintainer instead.
* Prefer adapting an existing line over adding new code, and do not add abstractions, options, or defensive checks that the task does not require.
* Keep functions straightforward; do not split every step into a helper.
* Do not add comments, unless the code would otherwise be misleading to a maintainer.
    In particular, no comments that restate the code or describe the change, the bug, or its history: that belongs in the commit message.
* Do not edit or remove existing comments unless the change makes them wrong.
* Keep tests minimal: cover the changed behavior once, preferably by extending an existing test, and do not test each function individually.
    Excessive tests bury reviewers and make the code harder to change.
* Before committing, review the full diff (`git diff HEAD`) once more, to simplify it: a first working version can usually be made considerably smaller.
    Revert every hunk that is not strictly needed.
