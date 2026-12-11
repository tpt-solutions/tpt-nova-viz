# Web

A single page that draws a slice of a synthetic volume in the browser, using the WebAssembly
build of `tpt-nova-viz-web`. It is a starting point for your own page.

Build the package into this folder, then serve the folder with any static server:

```sh
wasm-pack build crates/tpt-nova-viz-web --target web --out-dir ../../templates/web/pkg
python -m http.server 8000 --directory templates/web
```

Then open <http://localhost:8000>. The page has not been tested in a browser by the project yet.
Browsers refuse WebAssembly modules from `file://` addresses, so serve the folder rather than
opening the file directly.
