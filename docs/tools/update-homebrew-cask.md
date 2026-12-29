# update-homebrew-cask

The tap that `brew tap biks2013-tools/untype` clones is https://github.com/biks2013-tools/homebrew-untype. It is maintained
only here, in `homebrew-tap/` (casks of untype and of untype studio, README); nothing is committed in the tap directly.
It was moved here from the Swift project on 2026-12-29.

After a release is published in `biks2013-tools/untype`:

```sh
scripts/update-homebrew-cask.sh --version <version> --build <N> --sha256 <SHA-256 of the dmg> --push
git push origin main
```

`--push` commits the cask and publishes the committed `homebrew-tap/` as one commit on top of the tap's head. It refuses when
the tap has content `homebrew-tap/` never had: bring that here and commit it first. `Casks/untype.rb` is generated: change
its text in the script. Other changes (README, `untype-studio.rb`): commit them, then `--push-only`.

On a new clone: `git remote add homebrew-tap https://github.com/biks2013-tools/homebrew-untype.git`.

Check, after `git -C "$(brew --repo biks2013-tools/untype)" pull`: `brew style`, `brew audit --cask --online --strict` and
`brew livecheck --cask`, each with `biks2013-tools/untype/untype`.

Do not try `brew install --cask untype` on a Mac where untype runs: it quits the app. Use `--appdir="$(mktemp -d)"`.
