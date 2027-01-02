# Swagger UI 5.33.0 (vendored)

The `openapi-ui` feature of `ferrum-alloy` embeds these files, unmodified,
from the npm package `swagger-ui-dist`. They are compiled into the binary;
nothing is fetched at build time or at runtime.

| | |
|---|---|
| Package | `swagger-ui-dist` 5.33.0 |
| Source | <https://registry.npmjs.org/swagger-ui-dist/-/swagger-ui-dist-5.33.0.tgz> |
| npm `dist.integrity` | `sha512-wpdK+m6BU5yj6pmUdMskZVTSWYG4DLglAx3sIhylloY37i8O37IrH+YEpqdXNfpaTGxILRBFzUqLF2jKqbfI7A==` |
| npm `dist.shasum` (SHA-1) | `db69b90adfa96e1d5ac2f40d1cdc31f3dc663780` |
| Tarball SHA-256 | `434c69385aa02154348e6dcce0076df3a25ed88f673ac16cf4fed3fcf62c3b1b` |
| Upstream | <https://github.com/swagger-api/swagger-ui> |
| License | Apache-2.0 (`LICENSE`, `NOTICE`); bundled third-party notices in `swagger-ui-bundle.js.LICENSE.txt`, completed by `../THIRD-PARTY-NOTICES.txt` |

The tarball matched the registry's `dist.integrity` before extraction.
`SHA256SUMS` lists the SHA-256 of every other file in this directory, and the
`openapi_ui_assets_match_the_manifest` test in
`crates/ferrum-alloy/tests/openapi_ui.rs` checks the served bytes and these
files against it.

Only these files are taken from the package:

- `swagger-ui-bundle.js`: Swagger UI with its dependencies, loaded by the page.
- `swagger-ui.css`: its stylesheet.
- `swagger-ui-bundle.js.LICENSE.txt`: the licenses of the dependencies inside the bundle (MIT, BSD-3-Clause, and DOMPurify under Apache-2.0 or MPL-2.0). The bundle's first line points to it, so it is also served beside the bundle. It is not complete: it names some packages without their full notices and omits others.
- `LICENSE` and `NOTICE`: Swagger UI's license and notice.

The package's `index.html` and `swagger-initializer.js` are not used. Alloy
serves its own page and initializer (`crates/ferrum-alloy/src/openapi_ui/`),
which load nothing inline and nothing from another origin. The package's
`@scarf/scarf` dependency is an npm install hook; it is not part of these files
and never runs.

`../THIRD-PARTY-NOTICES.txt` is Alloy's own file, not part of the package. It
lists every package found in the bundle and the stylesheet, and the icons and RFC
grammars copied into them, with its full notice.
It is compiled in and served beside the bundle.

## Updating

1. Read the version's `dist.integrity` from
   `https://registry.npmjs.org/swagger-ui-dist`.
2. Download the tarball, check its SHA-512 against `dist.integrity`, and
   extract it.
3. Copy the files above into a new `assets/swagger-ui/<version>/` directory,
   regenerate `SHA256SUMS` with `shasum -a 256`, update this table, and
   point the `include_bytes!` paths in `src/openapi_ui.rs` and the test at the
   new directory. Remove the old directory.
4. Rewrite `../THIRD-PARTY-NOTICES.txt` for the new version:
   - Check out the version's tag of swagger-ui and run
     `npm ci --ignore-scripts`. Build `webpack/bundle.js` and
     `webpack/stylesheets.js` as its `build:bundle` and `build-stylesheets`
     scripts do, without network access.
   - Check that the results equal the published files. Only the commit and build
     time inside the bundle may differ.
   - List the packages of the modules in webpack's output chunks. Do not use the
     published `swagger-ui-bundle.js.map`: in 5.33.0 it belongs to an older build.
   - Take each notice from the installed package. Also look in the packages'
     sources for code copied from other projects, such as
     `hoist-non-react-statics` in `react-redux`; built files drop those comments.
   - Compare the SVG paths in both files with their icon sets (Entypo+, Material
     Icons, Octicons), and look for grammars copied from RFCs (`rfc` in the
     bundle). No package names them.
   - Keep the layout of the `Packages` table. The
     `the_third_party_notices_cover_every_listed_package` test reads it and
     checks that each package has its license text, and compares the licenses
     with the `license` expression in
     `crates/ferrum-alloy/Cargo.toml`. Update that expression and `deny.toml` if
     the licenses changed.
5. Review the bundle for new external URLs, `eval`, or inline styles that the
   page's Content-Security-Policy would block.
