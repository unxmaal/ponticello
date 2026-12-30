function column(elements, property) {
  try {
    return elements[property]();
  } catch (error) {
    // A bulk read of no elements fails with -1728 instead of giving an empty list.
    if (error.errorNumber === -1728 && elements.length === 0) return [];
    throw error;
  }
}

function list(music) {
  const playlists = music.userPlaylists;
  const pids = column(playlists, "persistentID");
  const names = column(playlists, "name");
  const kinds = column(playlists, "specialKind");
  return pids.map((pid, i) => [pid, names[i]]).filter((_, i) => kinds[i] === "none");
}

function playlist(music, pid) {
  const found = music.userPlaylists.whose({ persistentID: pid })[0];
  const name = found.name();
  const all = found.tracks;
  const onDisk = found.fileTracks;
  const pids = column(all, "persistentID");
  const tracks = {
    pid: pids,
    name: column(all, "name"),
    artist: column(all, "artist"),
    album: column(all, "album"),
    albumArtist: column(all, "albumArtist"),
    track: column(all, "trackNumber"),
    disc: column(all, "discNumber"),
    seconds: column(all, "duration"),
    size: column(all, "size"),
    kind: column(all, "kind"),
    class: column(all, "class"),
  };
  const filePids = column(onDisk, "persistentID");
  const locations = column(onDisk, "location");
  // Columns are joined by position, so a playlist that changed between the reads is refused.
  const same = (elements, before) =>
    JSON.stringify(column(elements, "persistentID")) === JSON.stringify(before);
  if (!same(all, pids) || !same(onDisk, filePids)) throw new Error("PONTICELLO_PLAYLIST_CHANGED");
  const files = {};
  filePids.forEach((id, i) => {
    files[id] = locations[i] === null ? null : locations[i].toString();
  });
  return { pid, name, tracks, files };
}

function unix(date) {
  return date ? Math.floor(date.getTime() / 1000) : null;
}

function facts(music) {
  const files = music.libraryPlaylists[0].fileTracks;
  const pids = column(files, "persistentID");
  const tracks = {
    pid: pids,
    name: column(files, "name"),
    artist: column(files, "artist"),
    album: column(files, "album"),
    albumArtist: column(files, "albumArtist"),
    genre: column(files, "genre"),
    kind: column(files, "kind"),
    year: column(files, "year"),
    seconds: column(files, "duration"),
    size: column(files, "size"),
    rating: column(files, "rating"),
    plays: column(files, "playedCount"),
    skips: column(files, "skippedCount"),
    lastPlay: column(files, "playedDate").map(unix),
    lastSkip: column(files, "skippedDate").map(unix),
    added: column(files, "dateAdded").map(unix),
    favorite: column(files, "favorited"),
    checked: column(files, "enabled"),
  };
  // Columns are joined by position, so a library that changed between the reads is refused.
  if (JSON.stringify(column(files, "persistentID")) !== JSON.stringify(pids)) {
    throw new Error("PONTICELLO_LIBRARY_CHANGED");
  }
  return tracks;
}

function run(argv) {
  const music = Application("Music");
  if (!music.running()) throw new Error("PONTICELLO_NOT_RUNNING");
  if (argv[0] === "list") return JSON.stringify(list(music));
  if (argv[0] === "playlist") return JSON.stringify(playlist(music, argv[1]));
  if (argv[0] === "facts") return JSON.stringify(facts(music));
  throw new Error("unknown command: " + argv[0]);
}
