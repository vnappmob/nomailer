# @nomailer/editor

The message editor of NoMailer: a [TipTap](https://tiptap.dev) setup with the
extensions NoMailer needs (text style, alignment and indent, pictures held as
`data:` URLs, the quote block, tables, the composer's keys and paste cleaning),
the formatting toolbar and the editor's own dialogs (link and alt text).

The package is private and lives in this repository as an npm workspace of
`ui/` (decision D94). It is built so that it can move to a repository of its own:

- It imports nothing from `ui/src`, the bridge or `@tauri-apps/*`; `scripts/ci.sh`
  checks this.
- Its dependencies are TipTap and Svelte. The app passes in everything else:
  the icon set and colour popover (`ToolbarHost`), the menu that opens below a
  button, the default font and size, and callbacks for pictures, templates,
  signatures, emoji and the link dialog.
- It gives back HTML and events. What may be sent is decided in the core
  (`sanitize_composed`), never here.

## Use

```ts
import { createEditor, Toolbar, LinkDialog } from "@nomailer/editor";

const editor = createEditor({ kind: "composer", element, content: html, onLink });
```

`kind` is `composer`, `signature` or `template`; it selects the extension set.
`@nomailer/editor/format` exports the pure formatting helpers and constants, so
code that runs without a DOM (the Node test runner) can import them alone.

## Tests

```sh
npm --prefix ui/packages/editor test
```

`npm --prefix ui test` runs them as well.
