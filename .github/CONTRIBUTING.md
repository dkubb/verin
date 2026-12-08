# Contributing

## Pull Requests

Use `.github/pull_request_template.md` for every pull request. Keep the final
description brief, reviewable, and specific to the branch.

Set the assignee to the person doing the work on the pull request.

Use conventional commit syntax for pull request titles:
`type(scope): imperative summary`.

## Commit Messages

Follow the
[git-review skill](https://github.com/dkubb/skills/blob/main/skills/git-review/SKILL.md)
when writing commit messages.

Write commit messages, pull request descriptions, and review comments with
concise and clear language.

### Summary

Write point-form changes in the same order as the commits when practical. Match
the action verbs used by the git commits when possible. Use the action verbs
and ordering from the
[`atomic-changes` skill](https://github.com/dkubb/skills/blob/main/skills/atomic-changes/SKILL.md)
instead of inventing local wording. This keeps summaries consistent without
copying skill text that can drift.

For atomic commit decomposition and ordering, the advice in
[`atomic-changes/references/commits.md`](https://github.com/dkubb/skills/blob/main/skills/atomic-changes/references/commits.md)
is strongly preferred. Atomic, ordered commits make review easier because each
commit has one reason to exist and can be checked on its own.

When an agent prepares or updates a non-trivial pull request, it should prompt
the user about whether to clean up the branch into reviewable atomic commits.
The user may choose to do that work, skip it, or store a local memory if they
want the same choice by default in future sessions.

### Description

Describe why the change exists and what it does. Include how it works only when
the implementation is novel or technically important. Do not add `What`, `Why`,
or `How` labels.

### Dependencies

Include a `Dependencies` section only for stacked pull requests or other real
PR dependencies. List dependencies in topologically sorted order. Use `[x]` for
merged dependencies and `[ ]` for unmerged dependencies.

### Acceptance

Use `Acceptance` sparingly. Include it only for human verification that cannot
reasonably be asserted by CI. Omit the section when the only checks are CI
gates such as lint, type-check, tests, or database tests.
