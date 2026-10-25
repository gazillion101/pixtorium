//! What outlives a session (docs/requirements/storage.md): settings, your
//! looks and the open images. On the desktop, files in the settings and
//! data folders; on the web, the site's localStorage (settings, looks) and
//! IndexedDB (the session). The rest of the editor only names items.

#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

/// The kept items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Settings,
    Looks,
    /// recorded macros.
    Macros,
}

#[cfg(not(target_arch = "wasm32"))]
fn file(item: Item) -> Option<PathBuf> {
    let settings = crate::ui::settings::path()?;
    Some(match item {
        Item::Settings => settings,
        Item::Looks => settings.with_file_name("looks.json"),
        Item::Macros => settings.with_file_name("macros.json"),
    })
}

/// Writes `text` to `p` through a temporary file, so a crash never leaves
/// half a file (ST-3); private to the user where the system allows (ST-9).
#[cfg(not(target_arch = "wasm32"))]
fn write_file(p: &std::path::Path, bytes: &[u8], private: bool) -> Result<(), String> {
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = private;
    std::fs::rename(&tmp, p).map_err(|e| e.to_string())
}

#[cfg(not(target_arch = "wasm32"))]
pub fn read(item: Item) -> Option<String> {
    std::fs::read_to_string(file(item)?).ok()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn write(item: Item, text: &str) -> Result<(), String> {
    let Some(p) = file(item) else { return Ok(()) };
    write_file(&p, text.as_bytes(), item == Item::Settings)
}

#[cfg(target_arch = "wasm32")]
fn key(item: Item) -> &'static str {
    match item {
        Item::Settings => "pixtorium:settings",
        Item::Looks => "pixtorium:looks",
        Item::Macros => "pixtorium:macros",
    }
}

#[cfg(target_arch = "wasm32")]
fn local() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

#[cfg(target_arch = "wasm32")]
pub fn read(item: Item) -> Option<String> {
    local()?.get_item(key(item)).ok().flatten()
}

#[cfg(target_arch = "wasm32")]
pub fn write(item: Item, text: &str) -> Result<(), String> {
    local()
        .ok_or("this browser keeps no settings for this site")?
        .set_item(key(item), text)
        .map_err(|_| "the browser's storage for this site is full or blocked".to_string())
}

// ------------------------------------------------------------- session

/// One open image as kept: its name, its file (desktop), and its layers as
/// OpenRaster.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept {
    pub name: String,
    pub path: Option<String>,
    pub ora: Vec<u8>,
    /// It had changes not saved to its file.
    pub modified: bool,
}

/// The open images, and which was active.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Session {
    pub images: Vec<Kept>,
    pub active: usize,
}

const MAGIC: &[u8; 4] = b"PXSN";

impl Session {
    /// One block of bytes: magic, version, active, then each image's name,
    /// path, OpenRaster data and whether it had unsaved changes (one
    /// byte), each with its length. Version 1 had no changes part (every
    /// image counts as changed).
    pub fn encode(&self) -> Vec<u8> {
        let mut v = MAGIC.to_vec();
        v.extend(2u32.to_be_bytes());
        v.extend((self.active as u32).to_be_bytes());
        v.extend((self.images.len() as u32).to_be_bytes());
        for k in &self.images {
            for part in [
                k.name.as_bytes(),
                k.path.as_deref().unwrap_or("").as_bytes(),
                &k.ora,
                &[k.modified as u8],
            ] {
                v.extend((part.len() as u32).to_be_bytes());
                v.extend(part);
            }
        }
        v
    }

    pub fn decode(b: &[u8]) -> Option<Session> {
        struct Cursor<'a>(&'a [u8], usize);
        impl<'a> Cursor<'a> {
            fn take(&mut self, n: usize) -> Option<&'a [u8]> {
                let s = self.0.get(self.1..self.1.checked_add(n)?)?;
                self.1 += n;
                Some(s)
            }
            fn num(&mut self) -> Option<usize> {
                Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?) as usize)
            }
            fn part(&mut self) -> Option<&'a [u8]> {
                let n = self.num()?;
                self.take(n)
            }
        }
        let mut c = Cursor(b, 0);
        if c.take(4)? != MAGIC {
            return None;
        }
        let version = c.num()?;
        if !(1..=2).contains(&version) {
            return None;
        }
        let active = c.num()?;
        let n = c.num()?;
        let mut images = Vec::new();
        for _ in 0..n.min(1024) {
            let name = String::from_utf8(c.part()?.to_vec()).ok()?;
            let path = String::from_utf8(c.part()?.to_vec()).ok()?;
            let ora = c.part()?.to_vec();
            let modified = version == 1 || c.part()? != [0];
            images.push(Kept {
                name,
                path: (!path.is_empty()).then_some(path),
                ora,
                modified,
            });
        }
        Some(Session { active, images })
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn session_file() -> Option<PathBuf> {
    // Beside a settings file given by PIXTORIUM_SETTINGS (tests, ad hoc
    // runs); else in the data folder.
    if std::env::var_os("PIXTORIUM_SETTINGS").is_some_and(|p| !p.is_empty()) {
        return Some(crate::ui::settings::path()?.with_file_name("session.bin"));
    }
    Some(crate::assistant::local::data_dir()?.join("session.bin"))
}

/// Where an editor's session is kept, fixed when it starts.
#[derive(Clone, Debug, Default)]
pub struct Place(#[cfg(not(target_arch = "wasm32"))] Option<PathBuf>);

/// Keeps the session (replacing the last one); an empty session clears it.
#[cfg(not(target_arch = "wasm32"))]
pub fn save_session(place: &Place, s: &Session) -> Result<(), String> {
    let Some(p) = &place.0 else { return Ok(()) };
    if s.images.is_empty() {
        let _ = std::fs::remove_file(p);
        return Ok(());
    }
    write_file(p, &s.encode(), true)
}

/// Starts reading the kept session; [`loaded_session`] gives it when ready
/// (at once on the desktop). Returns where this editor keeps it.
#[cfg(not(target_arch = "wasm32"))]
pub fn request_session() -> Place {
    let place = session_file();
    let s = place
        .as_ref()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| Session::decode(&b));
    LOADED.with(|l| *l.borrow_mut() = Some(s));
    Place(place)
}

thread_local! {
    /// The kept session, once read: Some(None) when there was none.
    static LOADED: std::cell::RefCell<Option<Option<Session>>> = const { std::cell::RefCell::new(None) };
}

/// The session read by [`request_session`]: None while still reading, then
/// once Some(the session, if there was one).
pub fn loaded_session() -> Option<Option<Session>> {
    LOADED.with(|l| l.borrow_mut().take())
}

#[cfg(target_arch = "wasm32")]
mod idb {
    //! The session in IndexedDB: database `pixtorium`, store `session`,
    //! one record `current`.
    use super::{LOADED, Session};
    use std::cell::RefCell;
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::Closure;

    thread_local! {
        static DB: RefCell<Option<web_sys::IdbDatabase>> = const { RefCell::new(None) };
        /// A save asked for before the database was open.
        static PENDING: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
        /// ST-7: session writes started and not yet finished.
        static WRITING: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        /// ST-8: why the session cannot be kept, once known.
        static PROBLEM: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    /// ST-8: why the session cannot be kept here, if it cannot.
    pub fn problem() -> Option<String> {
        PROBLEM.with(|p| p.borrow().clone())
    }

    const BLOCKED: &str =
        "this browser does not allow storing here (private browsing, or storage blocked)";

    fn fail(why: &str) {
        PROBLEM.with(|p| *p.borrow_mut() = Some(why.to_string()));
        // Nothing waits any more for a database that will not open.
        PENDING.with(|p| *p.borrow_mut() = None);
    }

    /// A failed write, said in words (the browser's error name otherwise).
    fn write_problem(e: &web_sys::Event) -> String {
        let name = e
            .target()
            .and_then(|t| t.dyn_into::<web_sys::IdbTransaction>().ok())
            .and_then(|t| t.error())
            .map(|d| d.name())
            .unwrap_or_default();
        if name == "QuotaExceededError" {
            crate::i18n::n_("the browser's storage for this site is full").into()
        } else if name.is_empty() {
            crate::i18n::n_("the browser did not store it").into()
        } else {
            crate::i18n::en_args("the browser did not store it ({name})", &[("name", &name)])
        }
    }

    /// ST-8: a write the session's worker could not make, said.
    pub fn set_problem(why: String) {
        PROBLEM.with(|p| *p.borrow_mut() = Some(why));
    }

    /// W-24: in the session's Web Worker, stores the bytes it made
    /// (the page's copies and its synchronous IndexedDB write of a large
    /// photo's session froze it for half a second after each change);
    /// `done` gets why it could not, or None once the write has finished.
    pub fn put_from_worker(bytes: &[u8], done: Box<dyn FnOnce(Option<String>)>) {
        let done = std::rc::Rc::new(RefCell::new(Some(done)));
        let finish = move |why: Option<String>| {
            if let Some(f) = done.borrow_mut().take() {
                f(why)
            }
        };
        let scope: web_sys::WorkerGlobalScope = js_sys::global().unchecked_into();
        let Some(factory) = scope.indexed_db().ok().flatten() else {
            return finish(Some(BLOCKED.into()));
        };
        let Ok(req) = factory.open_with_u32("pixtorium", 1) else {
            return finish(Some(BLOCKED.into()));
        };
        let upgrade = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
            if let Some(db) = e
                .target()
                .and_then(|t| t.dyn_into::<web_sys::IdbOpenDbRequest>().ok())
                .and_then(|r| r.result().ok())
                .and_then(|r| r.dyn_into::<web_sys::IdbDatabase>().ok())
            {
                let _ = db.create_object_store("session");
            }
        });
        req.set_onupgradeneeded(Some(upgrade.as_ref().unchecked_ref()));
        upgrade.forget();
        let data = (!bytes.is_empty()).then(|| js_sys::Uint8Array::from(bytes));
        let on_open = finish.clone();
        let ok = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
            let finish = on_open.clone();
            let db = e
                .target()
                .and_then(|t| t.dyn_into::<web_sys::IdbOpenDbRequest>().ok())
                .and_then(|r| r.result().ok())
                .and_then(|r| r.dyn_into::<web_sys::IdbDatabase>().ok());
            let Some(db) = db else {
                return finish(Some(BLOCKED.into()));
            };
            let Ok(tx) =
                db.transaction_with_str_and_mode("session", web_sys::IdbTransactionMode::Readwrite)
            else {
                return finish(Some(crate::i18n::n_("the browser did not store it").into()));
            };
            let Ok(s) = tx.object_store("session") else {
                return finish(Some(crate::i18n::n_("the browser did not store it").into()));
            };
            let _ = match &data {
                Some(d) => s.put_with_key(d, &"current".into()),
                None => s.delete(&"current".into()),
            };
            let (good, bad) = (finish.clone(), finish);
            let end = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
                good.clone()(None)
            });
            tx.set_oncomplete(Some(end.as_ref().unchecked_ref()));
            end.forget();
            let failed = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
                bad.clone()(Some(write_problem(&e)))
            });
            tx.set_onerror(Some(failed.as_ref().unchecked_ref()));
            tx.set_onabort(Some(failed.as_ref().unchecked_ref()));
            failed.forget();
        });
        req.set_onsuccess(Some(ok.as_ref().unchecked_ref()));
        ok.forget();
        let blocked = finish;
        let no = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
            blocked.clone()(Some(BLOCKED.into()))
        });
        req.set_onerror(Some(no.as_ref().unchecked_ref()));
        no.forget();
    }

    /// ST-7: a session write is waiting or under way.
    pub fn writing() -> bool {
        WRITING.with(|w| w.get() > 0) || PENDING.with(|p| p.borrow().is_some())
    }

    fn give(s: Option<Session>) {
        LOADED.with(|l| *l.borrow_mut() = Some(s));
    }

    pub fn open() {
        let Some(factory) = web_sys::window().and_then(|w| w.indexed_db().ok().flatten()) else {
            fail(BLOCKED);
            return give(None);
        };
        let Ok(req) = factory.open_with_u32("pixtorium", 1) else {
            fail(BLOCKED);
            return give(None);
        };
        let upgrade = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
            if let Some(db) = e
                .target()
                .and_then(|t| t.dyn_into::<web_sys::IdbOpenDbRequest>().ok())
                .and_then(|r| r.result().ok())
                .and_then(|r| r.dyn_into::<web_sys::IdbDatabase>().ok())
            {
                let _ = db.create_object_store("session");
            }
        });
        req.set_onupgradeneeded(Some(upgrade.as_ref().unchecked_ref()));
        upgrade.forget();
        let ok = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
            let db = e
                .target()
                .and_then(|t| t.dyn_into::<web_sys::IdbOpenDbRequest>().ok())
                .and_then(|r| r.result().ok())
                .and_then(|r| r.dyn_into::<web_sys::IdbDatabase>().ok());
            let Some(db) = db else { return give(None) };
            read(&db);
            DB.with(|d| *d.borrow_mut() = Some(db));
            if let Some(bytes) = PENDING.with(|p| p.borrow_mut().take()) {
                put(&bytes);
            }
        });
        req.set_onsuccess(Some(ok.as_ref().unchecked_ref()));
        ok.forget();
        let fail = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
            self::fail(BLOCKED);
            give(None)
        });
        req.set_onerror(Some(fail.as_ref().unchecked_ref()));
        fail.forget();
    }

    fn store(
        db: &web_sys::IdbDatabase,
        mode: web_sys::IdbTransactionMode,
    ) -> Option<web_sys::IdbObjectStore> {
        db.transaction_with_str_and_mode("session", mode)
            .ok()?
            .object_store("session")
            .ok()
    }

    fn read(db: &web_sys::IdbDatabase) {
        let Some(req) = store(db, web_sys::IdbTransactionMode::Readonly)
            .and_then(|s| s.get(&"current".into()).ok())
        else {
            return give(None);
        };
        let ok = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
            let s = e
                .target()
                .and_then(|t| t.dyn_into::<web_sys::IdbRequest>().ok())
                .and_then(|r| r.result().ok())
                .filter(|v| !v.is_undefined())
                .map(|v| js_sys::Uint8Array::new(&v).to_vec())
                .and_then(|b| Session::decode(&b));
            give(s);
        });
        req.set_onsuccess(Some(ok.as_ref().unchecked_ref()));
        ok.forget();
        let fail = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| give(None));
        req.set_onerror(Some(fail.as_ref().unchecked_ref()));
        fail.forget();
    }

    /// Stores the session (an empty one removes it).
    pub fn put(bytes: &[u8]) {
        let done = DB.with(|d| {
            let d = d.borrow();
            let Some(db) = d.as_ref() else { return false };
            let Ok(tx) =
                db.transaction_with_str_and_mode("session", web_sys::IdbTransactionMode::Readwrite)
            else {
                return true;
            };
            if let Ok(s) = tx.object_store("session") {
                if bytes.is_empty() {
                    let _ = s.delete(&"current".into());
                } else {
                    let _ = s.put_with_key(&js_sys::Uint8Array::from(bytes), &"current".into());
                }
                // ST-7: counted until the write has finished (or
                // failed), so leaving the page can ask to wait for it.
                WRITING.with(|w| w.set(w.get() + 1));
                let end = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
                    WRITING.with(|w| w.set(w.get().saturating_sub(1)));
                });
                tx.set_oncomplete(Some(end.as_ref().unchecked_ref()));
                end.forget();
                // ST-8: a write that fails (storage full, …) is said.
                let bad = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
                    WRITING.with(|w| w.set(w.get().saturating_sub(1)));
                    let why = write_problem(&e);
                    PROBLEM.with(|p| *p.borrow_mut() = Some(why));
                });
                tx.set_onerror(Some(bad.as_ref().unchecked_ref()));
                tx.set_onabort(Some(bad.as_ref().unchecked_ref()));
                bad.forget();
            }
            true
        });
        // Kept for when the database opens, unless it never will.
        if !done && problem().is_none() {
            PENDING.with(|p| *p.borrow_mut() = Some(bytes.to_vec()));
        }
    }
}

/// ST-8: why the session cannot be kept here, once known (the
/// desktop says so when its save fails).
#[cfg(target_arch = "wasm32")]
pub fn session_problem() -> Option<String> {
    idb::problem()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn session_problem() -> Option<String> {
    None
}

/// ST-7: a session write is waiting or under way (never on the
/// desktop, where it is written before the window closes).
#[cfg(target_arch = "wasm32")]
pub fn writing() -> bool {
    idb::writing() || ENCODING.with(|e| e.get() > 0)
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    /// W-24: sessions being made in the worker, not yet written.
    static ENCODING: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

/// W-24: a session being made away from the page (+1), or done
/// (-1); until then the page counts as still writing it (ST-7).
#[cfg(target_arch = "wasm32")]
pub fn session_encoding(delta: i32) {
    ENCODING.with(|e| e.set((e.get() + delta).max(0)));
}

/// W-24: a session already made into bytes ([`Session::encode`]).
#[cfg(target_arch = "wasm32")]
pub fn save_session_bytes(bytes: &[u8]) {
    idb::put(bytes);
}

#[cfg(target_arch = "wasm32")]
pub use idb::{put_from_worker, set_problem as set_session_problem};

#[cfg(not(target_arch = "wasm32"))]
pub fn writing() -> bool {
    false
}

#[cfg(target_arch = "wasm32")]
pub fn request_session() -> Place {
    idb::open();
    Place()
}

#[cfg(target_arch = "wasm32")]
pub fn save_session(_: &Place, s: &Session) -> Result<(), String> {
    idb::put(&if s.images.is_empty() {
        Vec::new()
    } else {
        s.encode()
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_round_trip_and_damage_is_ignored() {
        let s = Session {
            images: vec![
                Kept {
                    name: "a.png".into(),
                    path: Some("/tmp/a.png".into()),
                    ora: vec![1, 2, 3],
                    modified: false,
                },
                Kept {
                    name: "Untitled ü".into(),
                    path: None,
                    ora: vec![],
                    modified: true,
                },
            ],
            active: 1,
        };
        let b = s.encode();
        assert_eq!(Session::decode(&b), Some(s));
        for cut in 0..b.len() {
            assert!(Session::decode(&b[..cut]).is_none(), "cut at {cut}");
        }
        assert!(Session::decode(b"nonsense").is_none());
        // A session kept by an earlier version: every image counts as
        // changed.
        let mut old = MAGIC.to_vec();
        for n in [1u32, 0, 1, 1] {
            old.extend(n.to_be_bytes());
        }
        old.push(b'x');
        old.extend([0u32.to_be_bytes(), 0u32.to_be_bytes()].concat());
        let s = Session::decode(&old).expect("version 1");
        assert!(s.images[0].modified);
    }

    #[test]
    fn settings_looks_and_session_round_trip_through_files() {
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: tests that set this variable do so before reading it,
        // and point it at their own folders.
        unsafe { std::env::set_var("PIXTORIUM_SETTINGS", dir.path().join("pixtorium.ini")) };
        write(Item::Settings, "[MODE]\nEDGE=2\n").unwrap();
        write(Item::Looks, "[]").unwrap();
        assert_eq!(read(Item::Settings).as_deref(), Some("[MODE]\nEDGE=2\n"));
        assert_eq!(read(Item::Looks).as_deref(), Some("[]"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join("pixtorium.ini"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "the settings (with a key) are private");
        }
        let s = Session {
            images: vec![Kept {
                name: "x".into(),
                path: None,
                ora: vec![9; 10],
                modified: true,
            }],
            active: 0,
        };
        let place = request_session();
        save_session(&place, &s).unwrap();
        request_session();
        assert_eq!(loaded_session(), Some(Some(s)));
        save_session(&place, &Session::default()).unwrap();
        request_session();
        assert_eq!(loaded_session(), Some(None), "an empty session clears it");
    }
}
