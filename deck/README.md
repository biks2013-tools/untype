# untype user guide deck

A 53-slide HTML presentation for the people who use untype, describing build 131. It is about using the app and setting it up: getting started (install, permissions, keys or the speech model on the Mac, three set-ups to copy), dictation (hotkeys, overlay, operators, Push-to-Act, dictionary, Only my voice), meetings, the nine Settings panes with the advanced settings of the `.env` file, and everyday use with recipes and symptoms. It has no technical-design or developer material: that lives in `docs/` on `main`. Built on the **BikS2013 theme** (ink and copper on warm paper, Avenir Next, the BikS2013 wheel lockups) and decorated with photorealistic images generated for this purpose in the same palette and with real screenshots of the untype interface.

**Live deck (HTML):** https://biks2013-tools.github.io/untype/ — published automatically by GitHub Pages, see [Publishing](#publishing-github-pages).

## Deliverables

| File | Purpose |
|---|---|
| `untype-deck.html` | The self-contained deck (all images embedded). Open in any browser; arrow keys or the on-screen buttons navigate. Right-click for the in-deck menu (edit text, resize shapes, export to PDF, save an edited copy). |
| `untype-deck.pdf` | One page per slide, exported from the HTML with the skill's exporter. |

## Sources and how to rebuild

- `src/shell-head.html`, `src/slides.html`, `src/shell-tail.html`: the deck source, authored with `{{TOKEN}}` image placeholders.
- `images/generate-images.sh`: generates the photo set with `image-tool` (Azure OpenAI `gpt-image-2`) in the BikS2013 palette (charcoal ink, copper and amber accents, cream and paper surfaces; nothing teal). Existing PNGs are skipped, so delete a file to regenerate it. Prompts live in the script.
- `images/make-datauris.sh`: converts every PNG to a 1600 px JPEG and writes `assets/<name>.datauri.txt`, the form the embedder consumes. `assets/logo-*.datauri.txt` are the BikS2013 lockups, copied from the design skill's `BikS2013-Design/assets/`.
- `screens/`: pictures of the interface of build 131: Settings panes, overlay, dropdown, Push-to-Act, transcription window, meeting assistant. They are the app's real windows, drawn by its example scenes with made-up data, so they hold nothing personal. `screens/make-datauris.sh` turns them into `assets/ui-*.datauri.txt` (JPEG; PNG for what has transparent surroundings).
  - To take them again: in a copy of the app's source at the release (`git archive`), build the examples `settings_scenes`, `app_scenes` and `tool_windows_scenes` of the crate `untype`, and run `test_scripts/window-compare/{settings,app,tools}/run*.sh <scene> light|dark` with the work folders pointed at a temporary place. Each picture takes the keyboard for a moment.
  - The scenes were changed in that copy so that they show what an installed app shows: version label "build 131", the updater "up to date", the voice model as bundled ("Add my voice"), a window of 840 x 820, sample models and a sample meeting. The changes are not in the app's repository.
  - A picture taken from the running app instead must never show transcript text, keys or other personal content.
- `build.sh`: concatenates the sources, embeds the assets, inlines the deck menu with `--theme biks2013` (copper toolbars, the assistant briefed on the BikS2013 system), runs the strict verifier and exports the PDF. It runs the scripts in `tools/deck-kit/` and needs Chrome for the PDF.

```
./images/generate-images.sh   # only when images must be (re)generated
./images/make-datauris.sh
./screens/make-datauris.sh   # after replacing a screenshot
./build.sh                    # or ./build.sh --no-pdf
```

`untype-deck.src.html` is an intermediate file produced by the build.

## Publishing (GitHub Pages)

The HTML deck is published at **https://biks2013-tools.github.io/untype/** by the workflow `.github/workflows/deploy-deck.yml` (on the `deck` branch). Every push to `deck` that touches anything under `deck/` (or the workflow itself) rebuilds `untype-deck.html` from the sources (`./build.sh --no-pdf`) and deploys it as the site's `index.html`; the workflow can also be started by hand from the Actions tab (*Run workflow*). The PDF is not rebuilt by the workflow.

Both the workflow and `build.sh` use `tools/deck-kit/`: the scripts of the design skill that the build needs (embedder, deck menu, verifier, PDF exporter), refreshed from the skill by a maintainer script kept out of the repository, which keeps only the BikS2013 theme and leaves out the skill's other themes and their brands. Commit the refreshed `tools/deck-kit/` so the published deck carries the newer editing tools.

Repository settings the workflow relies on (already applied, in `biks2013-tools/untype`): Pages source = *GitHub Actions*; the `github-pages` environment allows deployments from the `deck` branch only.

The branch `deck` has no history in common with `main` and is never merged into it: it holds the guide alone, so that its pictures do not weigh on the source. Until 2026-12-30 the guide lived in `BikS2013-tools-history/untype-s`; its old address leads to the new one.
