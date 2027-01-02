// The process of one service of `config.ts`: reads the file, then runs the `run` of the service it is given, until that throws or
// is done, and says so on the pipe. Taloplex runs it again (`service.rs`): in a new process, so nothing of this one, e.g. a port, is held.
import { writeFileSync } from "node:fs";
import { alive, begin, mayBegin, failed, services } from "taloplex";

function end({ error, line }: { error?: string; line?: number }): never {
  try {
    // Short: it must fit beside an answer that nothing here reads any more.
    writeFileSync(3, `${JSON.stringify({ op: "ended", error: error?.slice(0, 1000).toWellFormed(), line })}\n`);
  } catch {
    // Taloplex is gone.
  }
  process.exit(0);
}

const fail = (thrown: unknown) => end(failed(thrown));
process.on("unhandledRejection", fail);
process.on("uncaughtException", fail);

try {
  // A loop stops this, and Taloplex ends the process. From here: the file may wait for a network before it is read and as it is.
  setInterval(() => {
    try {
      alive();
    } catch {
      process.exit(0);
    }
  }, 5000);
  // Turned off as this started: nothing of the file runs.
  await mayBegin();
  await import("./config.ts");
  const chosen = services.find((service) => service.id === process.argv[2]);
  if (!chosen) throw new Error("config.ts did not register it this time");
  begin();
  await chosen.run();
  end({});
} catch (thrown) {
  fail(thrown);
}
