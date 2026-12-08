# Homepage redesign — preparation of 8 November 2026

[Français](README.md)

**Status: integrated and built locally, not published.** The public site has
since moved to release `20261108-industrie-198687e6de8b` (published by another
session at 21:14). The redesign was rebuilt on that base and chained with the
SEO step documented in the local `../seo-20261108/` folder. The new
Industrie article is featured automatically. Figures below (396/397 files)
describe the first build on the Renseignement base. No VPS file, Nginx
configuration, DNS record or `current` link was changed.

## Purpose

Apply the redesign Fabrice approved on the design canvas (FR and EN homepages)
to `fr.html`, `en.html` and `index.html`: navy “From a proposal to its effect”
panel with numbered steps, “green dashboard” example with two status badges,
cards for the two overview pages, gold rule on the three questions, and a
reorganised catalogue (featured article + other sectors, three illustrated
cards, three thematic lists). Existing copy is not rewritten; only the badges,
the three theme headings and the “New” / “Other sectors” labels are added
(FR/EN, in `home-layout.json`). The thematic grouping is an editorial choice.

## Files and contract

The `--report` option creates a new file outside both release trees. Existing files are preserved.

- `build_home_redesign.py` (documented functions), `home-layout.json`,
  `test_build_home_redesign.py` (9 tests: witness, idempotence, future article
  insertion, refusals), and locally generated `build-report.json` (inventories and delta).
- Input: `/media/fpizzi/Lexar/renseignement-site-20261108/stage`, whose 396
  hashes equal the verified live inventory (still unchanged after the build).
- Output: `/media/fpizzi/Lexar/refonte-accueil-20261108/stage`, 397 files.
  Delta: `fr.html`, `en.html`, `index.html` (copy of `fr.html`) and the new
  `home.css`, whose rules are all scoped to `body.home-v2`; `site.css` and the
  other pages are unchanged.
- Compatible with `../prepare_article_addition.py`: one `<div class="article-grid">`
  remains; a card inserted right after it becomes the featured article, and a
  rerun of the script re-places everything else.

## Verification and limits

Tests 9 OK; local server: FR/EN, 31 internal links and 31 assets without error,
26 cards; geometry checked at 1024 px and 375 px, no horizontal overflow. Two
defects found and fixed (white scope note on navy; top grid not stacking on
mobile). Not done: full visual inspection (browser pane hidden after the first
screenshot). Pre-existing, out of scope: shared header links are 22 px tall.
Publishing needs a dedicated deployer allowing exactly these four files (same
baseline, lock, LIA witnesses and rollback) and Fabrice’s explicit approval.
