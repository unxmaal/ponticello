use crate::auth::check;
use crate::config::Config;
use crate::gallery::Gallery;
use crate::range::{parse_range, Range};
use crate::roots::{Opened, Roots};
use crate::snapshot::Snapshot;
use crate::source::{Served, Source, SourceError};
use axum::body::Body;
use axum::extract::rejection::FormRejection;
use axum::extract::{DefaultBodyLimit, Form, FromRequest, Path, Query, Request, State};
use axum::http::header::{
    ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ETAG, IF_RANGE, RANGE,
};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Json;
use ponticello_proto::envelope::{failed, ok};
use ponticello_proto::fingerprint::{fingerprint, SongPrint, MAX_FINGERPRINTS};
use ponticello_proto::ids::{make_id, IdKind};
use ponticello_proto::listen::Listen;
use ponticello_proto::photos::Photos;
use ponticello_proto::stars::Star;
use ponticello_proto::wire::{Playlist, SnapshotInfo};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::io::{Seek, SeekFrom};
use std::sync::Arc;
use std::time::Instant;
use tokio::io::AsyncReadExt;
use tokio_util::io::ReaderStream;

const BODY_LIMIT: usize = 16 * 1024;
// The stars of a whole library in one request.
const STARS_LIMIT: usize = 8 * 1024 * 1024;
const CHUNK: usize = 64 * 1024;
const MOST_LISTENS: usize = 25;
const LOG_NAME: usize = 64;

pub struct App {
    pub source: Source,
    pub roots: Arc<Roots>,
    pub config: Config,
    pub gallery: Option<Gallery>,
}

pub fn router(app: Arc<App>) -> axum::Router {
    let stars = get(serve)
        .post(serve)
        .layer(DefaultBodyLimit::max(STARS_LIMIT));
    axum::Router::new()
        .route("/rest/{method}", get(serve).post(serve))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .route("/rest/ponticelloStars", stars.clone())
        .route("/rest/ponticelloStars.view", stars)
        .with_state(app)
}

// Every handler gets its parameters here; the body wins over the query.
struct Params(HashMap<String, String>);

impl<S: Send + Sync> FromRequest<S> for Params {
    type Rejection = Response;

    async fn from_request(request: Request, state: &S) -> Result<Params, Response> {
        let unread = || reply(failed(0, "the parameters cannot be read"));
        let Query(mut params) =
            Query::<HashMap<String, String>>::try_from_uri(request.uri()).map_err(|_| unread())?;
        if request.method() == Method::POST {
            match Form::<HashMap<String, String>>::from_request(request, state).await {
                Ok(Form(body)) => params.extend(body),
                // A POST that is no form has only its query.
                Err(FormRejection::InvalidFormContentType(_)) => {}
                Err(error) if error.status() == StatusCode::PAYLOAD_TOO_LARGE => {
                    return Err(error.into_response())
                }
                Err(_) => return Err(unread()),
            }
        }
        Ok(Params(params))
    }
}

async fn serve(
    State(app): State<Arc<App>>,
    verb: Method,
    method: Option<Path<String>>,
    headers: HeaderMap,
    Params(params): Params,
) -> Response {
    let started = Instant::now();
    // Only the routes for stars have no method in their pattern.
    let method = method.map_or_else(|| "ponticelloStars".to_owned(), |Path(method)| method);
    // Only the method is logged: the key can be in the query, the body or a header.
    let name = log_name(&method);
    // Off the async threads, and a panic there comes back as an error.
    let response =
        tokio::task::spawn_blocking(move || answer(&app, &verb, &method, &params, &headers))
            .await
            .unwrap_or_else(|_| reply(failed(0, "internal error")));
    let ok = response
        .extensions()
        .get::<Replied>()
        .map_or(response.status().is_success(), |replied| replied.0);
    let result = if ok { "ok" } else { "failed" };
    eprintln!("{name} {result} {}ms", started.elapsed().as_millis());
    response
}

// The caller chooses the method text, so control characters are escaped and the length is capped.
fn log_name(method: &str) -> String {
    method
        .chars()
        .flat_map(|c| -> Vec<char> {
            if c.is_control() {
                c.escape_default().collect()
            } else {
                vec![c]
            }
        })
        .take(LOG_NAME)
        .collect()
}

fn answer(
    app: &App,
    verb: &Method,
    method: &str,
    params: &HashMap<String, String>,
    headers: &HeaderMap,
) -> Response {
    match method.strip_suffix(".view").unwrap_or(method) {
        "getOpenSubsonicExtensions" => reply(ok(Some("openSubsonicExtensions"), extensions())),
        "ping" => keyed(app, params, || reply(ok(None, Value::Null))),
        "getPlaylists" => keyed(app, params, || reply(playlists(app))),
        "getPlaylist" => keyed(app, params, || reply(playlist(app, params))),
        "getSong" => keyed(app, params, || reply(song(app, params))),
        "download" => keyed(app, params, || download(app, params, headers)),
        "ponticelloListens" => keyed(app, params, || reply(listens(app, verb, params))),
        "ponticelloStars" => keyed(app, params, || reply(stars(app, verb, params))),
        "ponticelloPhotos" => keyed(app, params, || reply(photos(app, verb))),
        "ponticelloFingerprints" => keyed(app, params, || reply(fingerprints(app, verb, params))),
        _ => reply(failed(0, "unknown method")),
    }
}

// Nothing is done for the request before its key is found good.
fn keyed(app: &App, params: &HashMap<String, String>, work: impl FnOnce() -> Response) -> Response {
    match check(params, &app.config.api_key_sha256) {
        Ok(()) => work(),
        Err(error) => reply(failed(error.code, &error.message)),
    }
}

fn download(app: &App, params: &HashMap<String, String>, headers: &HeaderMap) -> Response {
    if let Some(id) = params.get("id").filter(|id| id.starts_with("ph-")) {
        return match app.gallery.as_ref().and_then(|gallery| gallery.open(id)) {
            Some(opened) => send(opened, "image/jpeg".to_string(), headers),
            None => reply(failed(70, "not found")),
        };
    }
    let found = asked(app, params, |served, id| {
        let song = allowed(app, &served.snapshot)
            .flat_map(|list| &list.entry)
            .find(|song| song.id == id)?;
        let path = served.snapshot.paths.get(id)?.clone();
        Some((path, song.content_type.clone()))
    });
    let (path, content_type) = match found {
        Ok(found) => found,
        Err(refusal) => return reply(refusal),
    };
    match app.roots.open(&path) {
        Ok(opened) => send(opened, content_type, headers),
        Err(error) => {
            eprintln!("cannot open a file: {error:?}");
            unsent()
        }
    }
}

fn unsent() -> Response {
    reply(failed(
        0,
        "the file cannot be opened; check the media drive",
    ))
}

// Size and rev are those of the open file, and no more than that size is sent.
fn send(mut opened: Opened, content_type: String, headers: &HeaderMap) -> Response {
    let (size, rev) = (opened.size, opened.rev());
    let range = headers.get(RANGE).and_then(|value| value.to_str().ok());
    // An If-Range that cannot be read matches nothing.
    let if_range = headers
        .get(IF_RANGE)
        .map(|value| value.to_str().unwrap_or_default());
    let from = match parse_range(range, if_range, &rev, size) {
        Range::Whole => None,
        Range::From(from) => Some(from),
        Range::Bad => {
            let total = [(CONTENT_RANGE, format!("bytes */{size}"))];
            return (StatusCode::RANGE_NOT_SATISFIABLE, total).into_response();
        }
    };
    let start = from.unwrap_or(0);
    if let Err(error) = opened.file.seek(SeekFrom::Start(start)) {
        eprintln!("cannot seek in a file: {error}");
        return unsent();
    }
    let file = tokio::fs::File::from_std(opened.file).take(size - start);
    let head = [
        (CONTENT_TYPE, content_type),
        (CONTENT_LENGTH, (size - start).to_string()),
        (ACCEPT_RANGES, "bytes".to_string()),
        (ETAG, format!("\"{rev}\"")),
    ];
    let body = Body::from_stream(ReaderStream::with_capacity(file, CHUNK));
    match from {
        Some(from) => {
            let part = [(CONTENT_RANGE, format!("bytes {from}-{}/{size}", size - 1))];
            (StatusCode::PARTIAL_CONTENT, head, part, body).into_response()
        }
        None => (head, body).into_response(),
    }
}

fn playlists(app: &App) -> Value {
    match app.source.refresh() {
        Ok(served) => {
            let lists: Vec<_> = allowed(app, &served.snapshot)
                .map(|list| &list.info)
                .collect();
            ok(Some("playlists"), json!({ "playlist": lists }))
        }
        Err(error) => unavailable(&error),
    }
}

fn playlist(app: &App, params: &HashMap<String, String>) -> Value {
    let found = asked(app, params, |served, id| {
        let mut list = allowed(app, &served.snapshot)
            .find(|list| list.info.id == id)?
            .clone();
        let (held, skipped) = served.snapshot.absent.get(id).cloned().unwrap_or_default();
        list.ponticello = Some(SnapshotInfo {
            generation: served.snapshot.generation.clone(),
            as_of: served.snapshot.as_of,
            stale: served.stale,
            held,
            skipped,
            unapplied: served.unapplied,
        });
        Some(ok(Some("playlist"), json!(list)))
    });
    found.unwrap_or_else(|refusal| refusal)
}

fn song(app: &App, params: &HashMap<String, String>) -> Value {
    let found = asked(app, params, |served, id| {
        let song = allowed(app, &served.snapshot)
            .flat_map(|list| &list.entry)
            .find(|song| song.id == id)?;
        Some(ok(Some("song"), json!(song)))
    });
    found.unwrap_or_else(|refusal| refusal)
}

fn listens(app: &App, verb: &Method, params: &HashMap<String, String>) -> Value {
    if verb != Method::POST {
        return failed(0, "listens are sent with POST");
    }
    let Some(text) = params.get("listens") else {
        return failed(10, "parameter missing");
    };
    let listens: Vec<Listen> = match serde_json::from_str(text) {
        Ok(listens) => listens,
        Err(error) => {
            // The text of the error can quote the request, so only the place is logged.
            let (line, column) = (error.line(), error.column());
            eprintln!("cannot read the listens: line {line} column {column}");
            return failed(0, "the listens cannot be read");
        }
    };
    if listens.len() > MOST_LISTENS {
        return failed(0, "too many listens at once");
    }
    match app.source.take_listens(&listens) {
        Ok(receipt) => ok(Some("listens"), json!(receipt)),
        Err(error) => {
            eprintln!("cannot store the listens: {error}");
            failed(0, "the listens cannot be stored")
        }
    }
}

fn stars(app: &App, verb: &Method, params: &HashMap<String, String>) -> Value {
    if verb != Method::POST {
        return failed(0, "stars are sent with POST");
    }
    let Some(text) = params.get("stars") else {
        return failed(10, "parameter missing");
    };
    let player: Vec<Star> = match serde_json::from_str(text) {
        Ok(player) => player,
        Err(error) => {
            // The text of the error can quote the request, so only the place is logged.
            let (line, column) = (error.line(), error.column());
            eprintln!("cannot read the stars: line {line} column {column}");
            return failed(0, "the stars cannot be read");
        }
    };
    match app.source.take_stars(&player) {
        Ok(stars) => ok(Some("stars"), json!(stars)),
        Err(error) => {
            eprintln!("cannot keep the stars: {error}");
            failed(0, "the stars cannot be kept")
        }
    }
}

fn photos(app: &App, verb: &Method) -> Value {
    if verb != Method::POST {
        return failed(0, "photos are asked for with POST");
    }
    let Some(gallery) = &app.gallery else {
        let none = Photos {
            albums: Vec::new(),
            pending: 0,
            failed: Vec::new(),
        };
        return ok(Some("photos"), json!(none));
    };
    match gallery.photos() {
        Ok(photos) => ok(Some("photos"), json!(photos)),
        Err(error) => {
            // Only the kind: the rest of the text can name pictures and paths.
            let kind = error.split('(').next().unwrap_or_default();
            eprintln!("cannot read the photos: {kind}");
            failed(0, "the photos cannot be read")
        }
    }
}

// A song that is unknown or cannot be read is left out: the player then downloads it.
fn fingerprints(app: &App, verb: &Method, params: &HashMap<String, String>) -> Value {
    if verb != Method::POST {
        return failed(0, "fingerprints are asked for with POST");
    }
    let Some(text) = params.get("ids") else {
        return failed(10, "parameter missing");
    };
    let ids: BTreeSet<String> = match serde_json::from_str::<Vec<String>>(text) {
        Ok(ids) if ids.len() <= MAX_FINGERPRINTS => ids.into_iter().collect(),
        Ok(_) => return failed(0, "too many songs in one request"),
        Err(_) => return failed(0, "the ids cannot be read"),
    };
    let Some(served) = app.source.latest() else {
        return failed(0, "no playlists are read yet: call getPlaylists first");
    };
    let known: BTreeSet<&str> = allowed(app, &served.snapshot)
        .flat_map(|list| &list.entry)
        .map(|song| song.id.as_str())
        .filter(|id| ids.contains(*id))
        .collect();
    let prints: Vec<SongPrint> = known
        .into_iter()
        .filter_map(|id| {
            let mut opened = app.roots.open(served.snapshot.paths.get(id)?).ok()?;
            Some(SongPrint {
                id: id.to_owned(),
                rev: opened.rev(),
                fingerprint: fingerprint(&mut opened.file, opened.size).ok()?,
            })
        })
        .collect();
    ok(Some("fingerprints"), json!(prints))
}

// What was asked for by `id`, looked up in the last snapshot; an error is a reply.
fn asked<T>(
    app: &App,
    params: &HashMap<String, String>,
    find: impl FnOnce(&Served, &str) -> Option<T>,
) -> Result<T, Value> {
    let Some(id) = params.get("id") else {
        return Err(failed(10, "the parameter id is missing"));
    };
    let Some(served) = app.source.latest() else {
        return Err(failed(
            0,
            "no playlists are read yet: call getPlaylists first",
        ));
    };
    find(&served, id).ok_or_else(|| failed(70, "not found"))
}

fn allowed<'a>(app: &'a App, snapshot: &'a Snapshot) -> impl Iterator<Item = &'a Playlist> {
    snapshot.playlists.iter().filter(|list| {
        app.config
            .playlists
            .iter()
            .any(|pid| make_id(IdKind::Playlist, &app.config.instance, pid) == list.info.id)
    })
}

// The details can hold paths of the user's files, so they stay in the Mac's log.
fn unavailable(error: &SourceError) -> Value {
    eprintln!("cannot read the playlists: {error:?}");
    failed(
        0,
        match error {
            SourceError::Drive(_) => "a media drive is missing or wrong",
            SourceError::Library(_) => "Music does not answer",
            SourceError::LooksBroken(_) => "too many files are in doubt",
        },
    )
}

fn extensions() -> Value {
    [
        "apiKeyAuthentication",
        "formPost",
        "ponticelloSnapshot",
        "ponticelloHistory",
        "ponticelloFingerprints",
    ]
    .iter()
    .map(|name| json!({ "name": name, "versions": [1] }))
    .collect()
}

// Whether the envelope says ok; the log reads it from here.
#[derive(Clone, Copy)]
struct Replied(bool);

fn reply(value: Value) -> Response {
    let ok = value["subsonic-response"]["status"] == "ok";
    let mut response = Json(value).into_response();
    response.extensions_mut().insert(Replied(ok));
    response
}
