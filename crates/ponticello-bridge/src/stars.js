function column(elements, property) {
  try {
    return elements[property]();
  } catch (error) {
    // A bulk read of no elements fails with -1728 instead of giving an empty list.
    if (error.errorNumber === -1728 && elements.length === 0) return [];
    throw error;
  }
}

// A computed rating is Music's guess from the album, not a star anyone gave.
function given(kind, rating) {
  return kind === "user" ? rating : 0;
}

function read(music) {
  const files = music.libraryPlaylists[0].fileTracks;
  const pid = column(files, "persistentID");
  const ratings = column(files, "rating");
  const kinds = column(files, "ratingKind");
  // Columns are joined by position, so a library that changed between the reads is refused.
  if (JSON.stringify(column(files, "persistentID")) !== JSON.stringify(pid)) {
    throw new Error("PONTICELLO_LIBRARY_CHANGED");
  }
  return { pid, rating: ratings.map((rating, i) => given(kinds[i], rating)) };
}

function triples(args) {
  const usage = "usage: set PID BEFORE RATING ... (1 to 200 triples)";
  if (args.length === 0 || args.length % 3 !== 0 || args.length > 600) throw new Error(usage);
  const stars = (text) => /^[0-9]+$/.test(text) && Number(text) <= 100;
  const wishes = [];
  for (let i = 0; i < args.length; i += 3) {
    const [pid, before, rating] = args.slice(i, i + 3);
    if (!/^[0-9A-F]{16}$/.test(pid) || !stars(before) || !stars(rating)) throw new Error(usage);
    wishes.push({ pid, before: Number(before), rating: Number(rating) });
  }
  return wishes;
}

function write(music, { pid, before, rating }) {
  const matches = music.libraryPlaylists[0].fileTracks.whose({ persistentID: pid })();
  if (matches.length !== 1) return false;
  const track = matches[0];
  const present = () => given(track.ratingKind(), track.rating());
  const old = present();
  if (old === rating) return true;
  if (old !== before) return false;
  track.rating = rating;
  return present() === rating;
}

function set(music, args) {
  return triples(args)
    .filter((wish) => {
      try {
        return write(music, wish);
      } catch (error) {
        // A timeout or a refusal of access would fail every other track too.
        if (error.errorNumber === -1712 || error.errorNumber === -1743) throw error;
        return false;
      }
    })
    .map((wish) => wish.pid);
}

function run(argv) {
  const music = Application("Music");
  if (!music.running()) throw new Error("PONTICELLO_NOT_RUNNING");
  if (argv[0] === "read" && argv.length === 1) return JSON.stringify(read(music));
  if (argv[0] === "set") return JSON.stringify(set(music, argv.slice(1)));
  throw new Error("unknown command: " + argv.join(" "));
}
