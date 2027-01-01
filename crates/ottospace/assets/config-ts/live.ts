// The live process: a thread for each file with something live (`live-thread.ts`), started, asked and ended as Taloplex says, a line
// in for each. It runs no code of a file itself, so it always hears; what a thread says goes out on 3 with its file's name.
import { writeSync } from "node:fs";

type Line = { file: string; start?: true; end?: true; n?: number; id?: string; now?: unknown };

const threads = new Map<string, Worker>();

function start(file: string): void {
  const thread = new Worker(new URL("./live-thread.ts", import.meta.url).href, { argv: [file] });
  threads.set(file, thread);
  const say = (line: object) => {
    if (threads.get(file) === thread) writeSync(3, `${JSON.stringify({ ...line, file })}\n`);
  };
  thread.onmessage = ({ data }) => say(data);
  // What nothing in the file caught.
  thread.onerror = ({ message }) => {
    say({ broke: String(message) });
    thread.terminate();
  };
  thread.addEventListener("close", () => {
    say({ closed: true });
    if (threads.get(file) === thread) threads.delete(file);
  });
}

for await (const text of console) {
  const { file, start: starts, end, ...call }: Line = JSON.parse(text);
  if (starts) start(file);
  else if (end) threads.get(file)?.terminate();
  else threads.get(file)?.postMessage(call);
}
// Taloplex is gone.
process.exit(0);
