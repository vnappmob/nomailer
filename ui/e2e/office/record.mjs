#!/usr/bin/env node
/**
 * Asks a real reader process about the synthetic files of this folder, for the tests of the Office
 * file window (card ux-142).
 *
 *     node ui/e2e/office/record.mjs <nomailer-desktop> serve [folder]   answers on http://localhost:5208
 *     node ui/e2e/office/record.mjs <nomailer-desktop> record           also writes <file>.json here
 *
 * With `record`, open every file in the window (`office.html?file=…&live=http://localhost:5208`, as
 * `ux-142-office.spec.ts` does with NOMAILER_OFFICE_LIVE=http://localhost:5208) and stop with Ctrl+C:
 * each question and its answer is then in the file's JSON. Do it again after an update of the engine
 * or of `make.py`.
 */
import { spawn } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { basename, dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const [program, mode, folder = HERE] = process.argv.slice(2);
const KINDS = ["ask", "json", "bytes", "error", "event"];

/** One reader process; frames as in `apps/desktop/src/office/wire.rs`. */
class Reader {
  constructor(file) {
    this.waiting = new Map();
    this.last = 0;
    this.rest = Buffer.alloc(0);
    this.child = spawn(program, ["--office-reader", file], { stdio: ["pipe", "pipe", "inherit"] });
    this.child.stdout.on("data", (d) => this.take(d));
  }
  take(data) {
    this.rest = Buffer.concat([this.rest, data]);
    while (this.rest.length >= 4) {
      const length = this.rest.readUInt32LE(0);
      if (this.rest.length < 4 + length) return;
      const frame = this.rest.subarray(4, 4 + length);
      this.rest = this.rest.subarray(4 + length);
      const id = Number(frame.readBigUInt64LE(1));
      this.waiting.get(id)?.({ kind: KINDS[frame[0]], payload: Buffer.from(frame.subarray(9)) });
      this.waiting.delete(id);
    }
  }
  ask(method, args) {
    const id = ++this.last;
    const payload = Buffer.from(JSON.stringify(args ? { method, args } : { method }));
    const head = Buffer.alloc(13);
    head.writeUInt32LE(payload.length + 9, 0);
    head.writeBigUInt64LE(BigInt(id), 5);
    this.child.stdin.write(Buffer.concat([head, payload]));
    return new Promise((done) => this.waiting.set(id, done));
  }
}

const readers = new Map();
const recorded = new Map();
async function reader(file) {
  const name = basename(file);
  if (!readers.has(name)) {
    const made = new Reader(join(folder, name));
    readers.set(name, made.ask("open").then(() => made));
  }
  return readers.get(name);
}

const server = createServer(async (request, response) => {
  response.setHeader("access-control-allow-origin", "*");
  let body = "";
  for await (const part of request) body += part;
  const { file, method, args, key } = JSON.parse(body);
  const { kind, payload } = await (await reader(file)).ask(method, args);
  if (mode === "record" && kind !== "error" && !method.startsWith("font")) {
    if (!recorded.has(file)) recorded.set(file, {});
    recorded.get(file)[key] = kind === "json" ? { json: JSON.parse(payload) } : { bytes: payload.toString("base64") };
  }
  response.statusCode = kind === "error" ? 500 : 200;
  response.setHeader("content-type", kind === "json" ? "application/json" : "application/octet-stream");
  response.end(payload);
});
server.listen(5208, "localhost");

process.on("SIGINT", stop);
process.on("SIGTERM", stop);
function stop() {
  for (const [file, answers] of recorded) {
    // The bundled fonts are not kept: the tests draw with the fonts of the computer.
    answers["fontFaces {}"] = { json: [] };
    const sorted = Object.fromEntries(Object.entries(answers).sort(([a], [b]) => (a < b ? -1 : 1)));
    const path = join(HERE, `${file}.json`);
    writeFileSync(path, `${JSON.stringify(sorted)}\n`);
    console.log(`${path}: ${Object.keys(sorted).length} answers, ${readFileSync(path).length} bytes`);
  }
  process.exit(0);
}
