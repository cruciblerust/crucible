# Crucible — site

The landing page (`index.html`), the docs shell (`docs.html`) and the changelog
(`changelog.html`) for
[cruciblerust.github.io/crucible](https://cruciblerust.github.io/crucible/).

The docs shell and the changelog read the Markdown from this repository's raw
`main` files — `README.md`, `MANUAL.md`, `HELP.md`, `DESIGN.md`, `RELEASE.md` —
through `assets/docs.js` (`data-repo` / `data-source` on `docs.html`) and
`assets/changelog.js`. There is no second copy of the documentation in the site.

## Local preview

```bash
python3 -m http.server -d site
```

The landing page works locally. The docs page fetches raw GitHub after the
repository is public; before that it shows the loading state. Once the repository
exists, `docs.html` is live and updates on the next page load after a doc merge.

## Publishing

`.github/workflows/pages.yml` publishes `site/` to GitHub Pages on a push to `main`
that touches `site/**`. The repository's Pages source must be **GitHub Actions**
(Settings → Pages → Build and deployment → GitHub Actions).

## Assets

`site.css`, `palettes.css`, `docs.css`, `site.js` and `docs.js` are shared with
the Crucible PHP site; `rust.css` is the small Rust layer (layout, terminal, cards).
There is no mascot: the wordmark and the code are the identity.
