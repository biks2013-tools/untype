<structure-and-conventions>
## Structure & Conventions — Documentation Map

<!-- Maintained automatically. The master copy is block/structure-and-conventions.md in
     the structure-and-conventions Claude Code plugin (repository
     BikS2013-coding-agents/structure-and-conventions-repo), which checks this copy at
     every session start and brings it up to date — edit the master, never this block. The block is committed with the repository on
     purpose: it tells anyone (human or agent) working with this repo where the
     project's documentation lives and how to read and maintain it. -->

### Where the documentation lives

- `docs/plans/` — every plan, one file per plan, named `plan-NNN-<indicative-description>.md`.
- `docs/design/` — all other planning and design documents:
  - `project-design.md` — the complete, always-current project design; update it with every new design or design change.
  - `project-functions.md` — the registry of all functional requirements and feature descriptions.
  - `configuration-guide.md` — the project's configuration guide, when one exists (structure below).
- `docs/reference/` — all reference material collected for the project.
- `docs/refined_requests/` — every refined request specification (create the folder if missing), one file per request named `refined-request-NNN-<slug>.md`. `NNN` is a zero-padded three-digit sequential number: the next number is the highest `NNN` already present in the folder plus one, starting at `001` — and when the category has an archive history branch, the archive's numbering counts too (see "Archiving historical documents" below). `<slug>` is the request slug reused by all downstream artifacts of the same request.
- `docs/prompts/` — every prompt created while working on the project (create the folder if missing), one file per prompt named `NNN-<indicative-description>.md`. `NNN` is a zero-padded three-digit sequential number: the next number is the highest `NNN` already present in the folder plus one, starting at `001` — and when the category has an archive history branch, the archive's numbering counts too (see "Archiving historical documents" below). The description states the prompt's use and purpose.
- `docs/tools/<tool-name>.md` — one dedicated documentation file per project tool.
- `test_scripts/` — every test script goes here; create the folder if it doesn't exist.
- `Issues - Pending Items.md` (project root) — the register of every issue, pending item, inconsistency, or discrepancy detected while working on the project. Pending items come first (most critical and important on top), completed items after. Whenever a defect or issue is fixed, check this file for an item to remove.

### How to use the documentation

- Every time an issue is solved, it must be resolved AND both the issue and the solution must be thoroughly documented.
- This file's "Tools" section (when present) lists each project tool with a one-or-two-sentence description of what it is capable of and the relative path to its dedicated documentation file under `docs/tools/` — retrieve the full documentation from there whenever it is needed. Full tool documentation must never be inlined into this file.
- Before writing any code script, consult the "Tools" section and the documentation under `docs/tools/` to check whether the planned code fits the scope of an existing tool. If so, implement it as an extension of that tool; otherwise build a generic, abstract version of the code as a new tool in the project's toolset, document it under `docs/tools/`, and reference it in the "Tools" section. The goal is to progressively grow the tools needed to test, evaluate, generate data, collect information, etc., and reuse them consistently.

### Archiving historical documents (history branches)

- A project MAY move accumulated historical, write-once process artifacts — deployment reports, codebase scans, refined requests, plans, session handoffs, and similar — off the default branch to keep its documentation lean. Living, authoritative documents (`project-design.md`, `project-functions.md`, the guides, tool docs, the issue register) are never archived.
- Each archived category gets a dedicated **orphan, docs-only branch** named `<category>-history`, whose tree contains ONLY that category's files at their original repository paths — so retrieval paths never change: `git show <category>-history:<original-path>`, no branch switching required. A pointer note/README stays in the category's folder on the default branch stating the branch name, the retrieval command, and (for numbered categories) the next number. Archive branches are append-only: never rebase, rewrite, delete, or merge them.
- **Numbering across the archive**: for every `NNN`-numbered folder, the next number is `max(highest NNN in the folder, highest NNN on the category's archive branch) + 1`. Before creating the FIRST document of a numbered category, check whether an archive branch exists for it (the folder's README/pointer note, or `git branch --list --all '*-history'`) and continue from the archive's highest number — never restart at `001`, never reuse an archived number. The archive branch is authoritative over the pointer note's recorded "next number" if they disagree.
- **Migration** runs in a temporary linked worktree so the main checkout — and any uncommitted changes in it — is never disturbed: `git worktree add <tmp> <category>-history` (first-time archiving: `git worktree add --detach <tmp> <default-branch>`, then inside it `git switch --orphan <category>-history` and `git checkout <default-branch> -- <category-paths>`); bring the new artifacts over at their original paths and commit ONLY the category's files; then on the default branch `git rm` the migrated files, update the pointer note, and commit referencing the archive commit. Verify with `git ls-tree -r <category>-history --name-only` and a `git show` spot-check.
- The project's concrete category → branch registry (which categories are archived, under which branch names) is project-specific and lives OUTSIDE this synced block — typically a "Document Archiving Strategy" section in the project's CLAUDE.md.

<configuration-guide>
- A configuration guide, when requested, is created at `docs/design/configuration-guide.md` and explains:
  - When multiple configuration options exist (config file, env variables, CLI params, etc.), what the options are and the priority of each one.
  - The purpose and use of each configuration variable.
  - How the user can obtain such a configuration variable.
  - The recommended approach for storing or managing the variable.
  - Which options exist for the variable and what each option means for the project.
  - Any default value the parameter has.
  - For configuration parameters that expire (e.g., PAT keys, tokens), propose adding a parameter that captures the expiration date, so the app or service can proactively warn users to renew.
</configuration-guide>

</structure-and-conventions>

# untype

untype for the Mac, in Rust (folder `untype`, until 2026-12-29 `Untype-2`): since build 130 (2026-12-29) it is `untype.app` (`com.local.untype`) and replaces the Swift app it
was ported from (https://github.com/BikS2013-tools-history/untype-s, build 112, commit `4be0338`). Public repository: `biks2013-tools/untype`; the history before it is
in a private archive (remote `archive`, branch `archive-main`): never push it to `origin`.
The user guide is the branch `deck` of this repository (worktree `../untype-deck`), without history in common with `main`: never merge the
two. A push to it publishes https://biks2013-tools.github.io/untype/ (its `deck/README.md`).
What serves the iPhone app is **not here**: the video digest, channels, the video agent, spoken conversation, web search and the
tools for contacts, calendar and work mail were moved to `../Untype-iOS-2` on 2026-12-28, and must not come back. Windows is
`../untype-w2`. The UI is built with
GPUI through `gpui-kit` (GPUI + `gpui-component`).

**The source of truth is this repository: the Rust code and its tests** (the user's decision, 2026-12-29). Nothing here reads the
Swift app's code, and no work needs it. The fixtures of the tests (`crates/*/tests/fixtures`) hold what the Swift app did, recorded
in December 2026, and are not recorded again: when a behaviour changes on purpose, the expected value is changed by hand in the
same commit. The file formats under `~/.tool-agents/untype/` stay readable by the builds in use.

## Where things are

- `docs/design/porting-conventions.md` — the rules the code was written by (text, JSON, models, tests). Read before writing code.
- `docs/plans/plan-001-rust-port.md` — the record of the port from Swift (which file became which module). Finished.
- `docs/design/project-design.md` — the design of this project (crates, threads, how GPUI and AppKit meet).
- `Issues - Pending Items.md` — open issues first, then the dependency vetting log, then completed items.
- `crates/untype-core` — port of `Sources/UntypeCore`. `crates/untype-mac` — port of the non-UI part of `Sources/UntypeMac` (AppKit, Accessibility, audio through `objc2`). `crates/untype` — the app and CLI (`untype`), with the GPUI UI. `crates/untype-input-helper` — the helper executable.
- The meeting assistant's agent is Rust too: `crates/untype-mac/src/meeting_agent`, on the library Agent-RustLib (`../../../WorkTrail/Agent-RustLib`; loop, providers, catalogue of models, conversation files: change them there), run as `untype meeting-agent serve` by the app (no Node.js, no TypeScript in this project since 2026-12-29).

## Building

- The project folder is on a VirtioFS share, where rustc cannot memory-map files: `.cargo/config.toml` (this machine only, not in version control) sends build output to `~/.cache/untype-2/target`.
- `gpui-lib` and `agent-rustlib` come from their public repositories at the commit named in `Cargo.toml`. A change in a library reaches this app when it is pushed there and the `rev` here is raised; to try it before, `cargo --config 'patch."https://github.com/BikS2013-worktrail/gpui-lib".gpui-lib.path="../../../WorkTrail/gpui-lib"' …`.
- Rust 1.100.1 (`rust-toolchain.toml`): GPUI 0.3.0 does not build with 1.98.1.
- `cargo test -p untype-core`, `cargo test -p untype-mac`, `cargo run -p untype -- ui`.
- The installed app is `/Applications/untype.app`, installed by Homebrew (`biks2013-tools/untype/untype`). Package: `scripts/package-macos-app.sh --bundle-id com.local.untype --version 0.1.0 --build <n> --sign-identity 2C7D6068C232BA74073D56085DDBB04E5F14DF30 --notary-profile untype-notary --dmg`. Always this identity (Developer ID): macOS ties the permissions to it, and the updater of installed copies refuses any other.
- Releases (dmg, notarized zip, `SHA256SUMS`, tag `v<version>-b<build>`) go to this repository, `biks2013-tools/untype`; then the cask: `scripts/update-homebrew-cask.sh … --push`. The build number only goes up. The repository must stay public.
- **Copies up to build 130 look for updates in `BikS2013-tools-history/untype-s`** (through GitHub's redirect from `biks2013-tools/untype-s`; never create a repository of that name). The next release, the first whose updater looks here, goes to both repositories with the same files; so does each one after it while copies up to 130 are in use. That repository must stay public until then.
- A test app needs another `--bundle-id` and `--app-name`; with the real `~/.tool-agents/untype/`, only one of the two may run.
- No version-control operation unless the user asks for it.

## Guardrails carried over from the Swift project

- Push-to-talk and delivery of the text to the focused input are the two features that must never break; both are checked after any change that touches the hotkey, the session runtime, the overlay or the delivery code.
- `untype.app` is in daily use on this Mac. Never run `tccutil` against `com.local.untype`, and never rewrite its files while it runs. Tests use temporary folders, never the real `~/.tool-agents/untype/`.
- The repository is public: no key, no name or time of a real meeting, no recording, no personal path. `gitleaks` before a push.

## Tools

- `scripts/update-homebrew-cask.sh` — writes the Homebrew cask of a published release and publishes `homebrew-tap/` to `biks2013-tools/homebrew-untype`. Docs: `docs/tools/update-homebrew-cask.md`.

## Controls

The controls (buttons, fields, switches, check boxes, pop-ups, segmented controls, steppers, editors, scroll bars, form sections) come from the user's library `gpui-lib` (`../../../WorkTrail/gpui-lib`, its rules in its `CLAUDE.md`), since 2026-12-27. A control the library lacks is added there, with its test and its place in the example window; a number or colour of a control is never written here. The library is shared with Trail and Fixer: an addition must change nothing they draw. An upgrade of `gpui-kit` is made in the library and in every application together.
