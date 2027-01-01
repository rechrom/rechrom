mod support;

#[test]
fn input_list_and_datalist_options_follow_the_dom_owner() {
    support::run_html(
        r#"<!doctype html><body><div><input list="choices"><datalist id="choices"><option id="a" value="A"></option></datalist></div></body>"#,
        r#"
        function equal(a, b, message) { check(Object.is(a, b), message); }
        const parent = document.body.firstElementChild;
        document.body.removeChild(parent);
        const input = parent.firstElementChild, list = parent.lastElementChild;
        equal(input.list, list, 'disconnected tree');
        document.body.appendChild(parent);
        equal(input.list, list, 'connected tree');
        const options = list.options;
        check(options instanceof HTMLCollection, 'a live HTMLCollection');
        check(!(options instanceof HTMLOptionsCollection), 'not a select collection');
        equal(options.length, 1, 'initial membership');
        equal(options.namedItem('a'), list.firstElementChild, 'named lookup');
        const other = document.createElement('option');
        list.appendChild(other);
        equal(options, list.options, 'cached collection identity');
        equal(options[1], other, 'appended option');
        list.removeChild(other);
        equal(options.length, 1, 'removed option');
        for (const type of ['password', 'hidden', 'submit', 'reset', 'button', 'checkbox', 'radio', 'file', 'image']) {
            input.type = type;
            equal(input.list, null, type + ' ignores list');
        }
        for (const type of ['text', 'search', 'url', 'tel', 'email', 'number', 'color', 'range',
                            'date', 'datetime-local', 'month', 'time', 'week']) {
            input.type = type;
            equal(input.list, list, type + ' supports list');
        }
        const duplicate = document.createElement('div');
        duplicate.id = 'choices';
        parent.insertBefore(duplicate, list);
        equal(input.list, null, 'first matching ID is not a datalist');
        parent.removeChild(duplicate);
        equal(input.list, list, 'first matching ID restored');
        list.id = 'renamed';
        equal(input.list, null, 'renamed target');
        input.setAttribute('list', 'renamed');
        equal(input.list, list, 'changed list attribute');
        input.removeAttribute('list');
        equal(input.list, null, 'missing attribute');
        equal(Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'list').set, undefined, 'readonly list');
        "#,
        "datalist-bindings.js",
    );
}
