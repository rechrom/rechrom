// Generate the WebIDL bindings of idl/*.idl (copied from Chromium
// third_party/blink/renderer/modules/indexeddb and core/dom/dom_string_list
// at the pinned revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15;
// adaptations are named in each file's header) into $OUT_DIR/webidl.rs and
// the bootstrap installation of the bound interfaces into $OUT_DIR/webidl.js.
//
// Every bound member is native (`members::IndexedDBBinding`) over the
// Window store's IndexedDB objects. The EventHandler attributes
// (IDBRequest onsuccess / onerror, IDBOpenDBRequest onblocked /
// onupgradeneeded, IDBDatabase onabort / onclose / onerror /
// onversionchange, IDBTransaction onabort / oncomplete / onerror) are
// generated as the receivers' attribute event listeners. Not bound:
// IDBObjectStore / IDBIndex getAllRecords (IDBRecord). Window.indexedDB is
// a host member of the generated Window (webapi_window), answered by the
// facade from this area's factory.
use webidl_codegen::Binding;

fn main() {
    webidl_codegen::GenerateBindings(&[
        Binding {
            interface: "IDBFactory",
            native: &["open", "deleteDatabase", "cmp", "databases"],
            host: &[],
        },
        Binding {
            interface: "IDBRequest",
            native: &["result", "error", "source", "transaction", "readyState"],
            host: &[],
        },
        Binding {
            interface: "IDBOpenDBRequest",
            native: &[],
            host: &[],
        },
        Binding {
            interface: "IDBDatabase",
            native: &[
                "name", "version", "objectStoreNames", "transaction", "close",
                "createObjectStore", "deleteObjectStore",
            ],
            host: &[],
        },
        Binding {
            interface: "IDBTransaction",
            native: &[
                "objectStoreNames", "mode", "durability", "db", "error", "objectStore", "commit",
                "abort",
            ],
            host: &[],
        },
        Binding {
            interface: "IDBObjectStore",
            native: &[
                "name", "keyPath", "indexNames", "transaction", "autoIncrement", "put", "add",
                "delete", "clear", "get", "getKey", "getAll", "getAllKeys", "count",
                "openCursor", "openKeyCursor", "index", "createIndex", "deleteIndex",
            ],
            host: &[],
        },
        Binding {
            interface: "IDBIndex",
            native: &[
                "name", "objectStore", "keyPath", "multiEntry", "unique", "get", "getKey",
                "getAll", "getAllKeys", "count", "openCursor", "openKeyCursor",
            ],
            host: &[],
        },
        Binding {
            interface: "IDBCursor",
            native: &[
                "source", "direction", "key", "primaryKey", "request", "advance", "continue",
                "continuePrimaryKey", "update", "delete",
            ],
            host: &[],
        },
        Binding {
            interface: "IDBCursorWithValue",
            native: &["value"],
            host: &[],
        },
        Binding {
            interface: "IDBKeyRange",
            native: &[
                "lower", "upper", "lowerOpen", "upperOpen", "only", "lowerBound", "upperBound",
                "bound", "includes",
            ],
            host: &[],
        },
        Binding {
            interface: "IDBVersionChangeEvent",
            native: &["constructor", "oldVersion", "newVersion", "dataLoss", "dataLossMessage"],
            host: &[],
        },
        Binding {
            interface: "DOMStringList",
            native: &["length", "item", "contains", "iterable"],
            host: &[],
        },
    ]);
}
