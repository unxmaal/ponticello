function column(elements, property) {
  try {
    return elements[property]();
  } catch (error) {
    // A bulk read of no elements fails with -1728 instead of giving an empty list.
    if (error.errorNumber === -1728 && elements.length === 0) return [];
    throw error;
  }
}

// Every album, also those in folders, each one once.
function walk(photos) {
  const found = new Map();
  const visit = (container) => {
    const albums = container.albums;
    column(albums, "id").forEach((id, i) => found.set(id, albums[i]));
    const folders = container.folders;
    for (let i = 0; i < folders.length; i++) visit(folders[i]);
  };
  visit(photos);
  return found;
}

function unchanged(before, after) {
  if (JSON.stringify(before) !== JSON.stringify(after)) {
    throw new Error("PONTICELLO_LIBRARY_CHANGED");
  }
}

function albums(photos) {
  const found = walk(photos);
  const ids = [...found.keys()];
  const list = ids.map((id) => [id, found.get(id).name() || "", found.get(id).mediaItems.length]);
  unchanged(ids, [...walk(photos).keys()]);
  return list;
}

function album(photos, id) {
  const wanted = walk(photos).get(id);
  if (!wanted) throw new Error("PONTICELLO_ALBUM_MISSING");
  const media = wanted.mediaItems;
  const ids = column(media, "id");
  const number = (value) => Number(value) || 0;
  const items = {
    id: ids,
    filename: column(media, "filename").map((name) => name || ""),
    taken: column(media, "date").map((date) => (date ? Math.floor(date.getTime() / 1000) : 0)),
    width: column(media, "width").map(number),
    height: column(media, "height").map(number),
    size: column(media, "size").map(number),
  };
  const name = wanted.name() || "";
  unchanged(ids, column(media, "id"));
  return { id, name, items };
}

function run(argv) {
  const photos = Application("Photos");
  if (!photos.running()) throw new Error("PONTICELLO_NOT_RUNNING");
  const [command, ...args] = argv;
  if (command === "albums" && args.length === 0) return JSON.stringify(albums(photos));
  if (command === "album" && args.length === 1) return JSON.stringify(album(photos, args[0]));
  if (command === "export" && args.length === 2) {
    const [item, folder] = args;
    photos.export([photos.mediaItems.byId(item)], { to: Path(folder), usingOriginals: false });
    return "{}";
  }
  throw new Error("unknown command: " + argv.join(" "));
}
