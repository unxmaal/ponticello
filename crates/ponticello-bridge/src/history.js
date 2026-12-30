const FIELDS = {
  play: { count: "playedCount", date: "playedDate" },
  skip: { count: "skippedCount", date: "skippedDate" },
};

function checkPid(pid) {
  if (!/^[0-9A-F]{16}$/.test(pid)) throw new Error("bad persistent ID: " + pid);
}

function filesWith(music, pid) {
  checkPid(pid);
  return music.libraryPlaylists[0].fileTracks.whose({ persistentID: pid })();
}

function unix(date) {
  return date ? Math.floor(date.getTime() / 1000) : null;
}

function column(elements, property) {
  try {
    return elements[property]();
  } catch (error) {
    // A bulk read of no elements fails with -1728 instead of giving an empty list.
    if (error.errorNumber === -1728 && elements.length === 0) return [];
    throw error;
  }
}

// Whole columns: asking one track at a time took 84 ms for each.
function facts(music, pids) {
  pids.forEach(checkPid);
  const files = music.libraryPlaylists[0].fileTracks;
  const ids = column(files, "persistentID");
  const plays = column(files, "playedCount");
  const lastPlay = column(files, "playedDate");
  const skips = column(files, "skippedCount");
  const lastSkip = column(files, "skippedDate");
  // Columns are joined by position, so a library that changed between the reads is refused.
  if (JSON.stringify(column(files, "persistentID")) !== JSON.stringify(ids)) {
    throw new Error("PONTICELLO_LIBRARY_CHANGED");
  }
  const wanted = new Set(pids);
  const found = {};
  ids.forEach((pid, i) => {
    if (!wanted.has(pid)) return;
    found[pid] = { plays: plays[i], lastPlay: unix(lastPlay[i]), skips: skips[i], lastSkip: unix(lastSkip[i]) };
  });
  return found;
}

function set(music, args) {
  const [pid, kind, count, seconds] = args;
  const whole = /^[0-9]+$/;
  const good = args.length === 4 && Object.hasOwn(FIELDS, kind) && whole.test(count) && whole.test(seconds);
  if (!good) throw new Error("usage: set PID play|skip COUNT SECONDS");
  const matches = filesWith(music, pid);
  if (matches.length !== 1) throw new Error(`${matches.length} file tracks with persistent ID ${pid}`);
  matches[0][FIELDS[kind].count] = Number(count);
  matches[0][FIELDS[kind].date] = new Date(Number(seconds) * 1000);
  return {};
}

function run(argv) {
  const music = Application("Music");
  if (!music.running()) throw new Error("PONTICELLO_NOT_RUNNING");
  if (argv[0] === "facts") return JSON.stringify(facts(music, argv.slice(1)));
  if (argv[0] === "set") return JSON.stringify(set(music, argv.slice(1)));
  throw new Error("unknown command: " + argv[0]);
}
