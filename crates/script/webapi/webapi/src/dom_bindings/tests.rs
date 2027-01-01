    use super::*;
    use crate::DOMBootstrapSource;
    use dom::dom_mutation::ApplyDOMMutations;
    use dom::persistent_document::{DOMAttribute, DOMSlotAssignmentMode};
    use javascript::javascript_runtime::JavaScriptRuntime;
    use javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime;

    #[test]
    fn attach_shadow_publishes_tree_scope_and_slot_assignment_to_retained_dom() {
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
            "<html><body><x-host id='host'><span id='light'></span></x-host>\
             <x-host id='manual-host'><span id='manual-light' slot='named'></span></x-host>\
             </body></html>",
        )));
        let emit_document = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document.clone(),
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit_document.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                )
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings);
        assert!(runtime
            .Evaluate(&realm, DOMBootstrapSource(), "browser:dom-webidl")
            .Succeeded());
        let script = runtime.Evaluate(
            &realm,
            r#"
                    function check(value) { if (!value) throw new Error('shadow owner'); }
                    const host = document.getElementById('host');
                    const light = document.getElementById('light');
                    const root = host.attachShadow({mode:'open'});
                    const slot = document.createElement('slot');
                    slot.setAttribute('name','named');
                    root.appendChild(slot);
                    light.setAttribute('slot','named');
                    check(host.shadowRoot === root && root.host === host);
                    check(root.parentNode === null && root.querySelector('slot') === slot);

                    const manualHost = document.getElementById('manual-host');
                    const manualRoot = manualHost.attachShadow({mode:'open',slotAssignment:'manual'});
                    const manualSlot = document.createElement('slot');
                    manualSlot.setAttribute('name','named');
                    manualRoot.appendChild(manualSlot);
                    check(manualRoot.slotAssignment === 'manual');
                "#,
            "attach-shadow.js",
        );
        assert!(script.Succeeded(), "{:?}", script.exception);

        let owner = document.borrow();
        let tree = owner.GetDocument();
        let host = (0..tree.NodeCount())
            .find(|&index| {
                tree.Node(index)
                    .FindAttribute("id")
                    .is_some_and(|attribute| attribute.value == "host")
            })
            .unwrap();
        let light = (0..tree.NodeCount())
            .find(|&index| {
                tree.Node(index)
                    .FindAttribute("id")
                    .is_some_and(|attribute| attribute.value == "light")
            })
            .unwrap();
        let root = tree.ShadowRoot(host).expect("native shadow root owner");
        assert_eq!(tree.ShadowHost(root), Some(host));
        assert_eq!(
            tree.OwnerShadowHost(tree.Node(root).Children()[0]),
            Some(host)
        );
        assert_eq!(
            tree.AssignedSlot(light),
            tree.Node(root).Children().first().copied()
        );

        let manual_host = (0..tree.NodeCount())
            .find(|&index| {
                tree.Node(index)
                    .FindAttribute("id")
                    .is_some_and(|attribute| attribute.value == "manual-host")
            })
            .unwrap();
        let manual_light = (0..tree.NodeCount())
            .find(|&index| {
                tree.Node(index)
                    .FindAttribute("id")
                    .is_some_and(|attribute| attribute.value == "manual-light")
            })
            .unwrap();
        let manual_root = tree.ShadowRoot(manual_host).unwrap();
        assert_eq!(
            tree.ShadowRootSlotAssignment(manual_root),
            Some(DOMSlotAssignmentMode::kManual)
        );
        assert_eq!(tree.AssignedSlot(manual_light), None);
    }

    #[test]
    fn blocking_listener_targets_report_only_live_non_passive_registrations() {
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
            "<html><body><div id='passive'></div><div id='blocking'></div></body></html>",
        )));
        let blocking_id = {
            let owner = document.borrow();
            let document = owner.GetDocument();
            (0..document.NodeCount())
                .find_map(|index| {
                    document
                        .Node(index)
                        .FindAttribute("id")
                        .filter(|attribute| attribute.value == "blocking")
                        .map(|_| document.Node(index).Id())
                })
                .unwrap()
        };
        let emit_document = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document,
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit_document.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                )
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings.clone());
        assert!(runtime
            .Evaluate(&realm, DOMBootstrapSource(), "browser:dom-webidl")
            .Succeeded());
        assert!(runtime
            .Evaluate(
                &realm,
                r#"
                    const passiveWheel = () => {};
                    const blockingWheel = () => {};
                    document.getElementById('passive').addEventListener(
                        'wheel', passiveWheel, { passive: true });
                    document.getElementById('blocking').addEventListener(
                        'wheel', blockingWheel);
                "#,
                "blocking-wheel-targets.js",
            )
            .Succeeded());
        assert_eq!(
            bindings.borrow().BlockingListenerTargets("wheel"),
            vec![blocking_id]
        );
        assert!(runtime
            .Evaluate(
                &realm,
                "document.getElementById('blocking').removeEventListener('wheel', blockingWheel);",
                "remove-blocking-wheel-target.js",
            )
            .Succeeded());
        assert!(bindings
            .borrow()
            .BlockingListenerTargets("wheel")
            .is_empty());
        assert!(runtime
            .Evaluate(
                &realm,
                "window.addEventListener('wheel', blockingWheel);",
                "window-blocking-wheel-target.js",
            )
            .Succeeded());
        assert_eq!(bindings.borrow().BlockingListenerTargets("wheel"), vec![0]);
    }

    #[test]
    fn sibling_getters_follow_live_tree_without_creating_collections() {
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
            "<html><body><div id='box'>alpha<!-- comment --><span id='left'></span>omega<b id='right'></b></div></body></html>",
        )));
        let emit_document = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document,
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit_document.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                )
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings.clone());
        assert!(runtime
            .Evaluate(&realm, DOMBootstrapSource(), "browser:dom-webidl")
            .Succeeded());
        let collections = bindings.borrow().collections.borrow().len();
        assert!(runtime.Evaluate(&realm, r#"
            function check(value) { if (!value) throw new Error('sibling query'); }
            const box = document.getElementById('box');
            const left = document.getElementById('left'), right = document.getElementById('right');
            const first = box.firstChild, comment = first.nextSibling, text = left.nextSibling;
            check(first.previousSibling === null && first.previousElementSibling === null);
            check(comment.nodeType === 8 && comment.previousSibling === first && comment.nextSibling === left);
            check(first.nextElementSibling === left && text.previousElementSibling === left && text.nextElementSibling === right);
            check(left.previousElementSibling === null && left.nextElementSibling === right);
            check(right.previousSibling === text && right.nextSibling === null && right.nextElementSibling === null);
        "#, "sibling-query.js").Succeeded());
        assert_eq!(bindings.borrow().collections.borrow().len(), collections);
        assert!(runtime.Evaluate(&realm, r#"
            const inserted = document.createElement('i');
            check(inserted.nextSibling === null && inserted.previousSibling === null);
            box.insertBefore(inserted, left);
            check(comment.nextSibling === inserted && left.previousSibling === inserted && first.nextElementSibling === inserted);
            box.removeChild(inserted);
            check(inserted.previousSibling === null && inserted.nextElementSibling === null && comment.nextSibling === left);
            box.appendChild(left);
            check(left.previousSibling === right && right.nextElementSibling === left && left.nextSibling === null);
        "#, "sibling-mutation.js").Succeeded());
    }

    #[test]
    fn parsed_dom_properties_mutations_and_template_serialization_match_source() {
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
            r#"<!doctype html><html><head></head><body><div id="box">one<!-- c -->two<span>three</span></div><input id="check" type="checkbox" checked value="seed"><textarea id="area">initial</textarea><select id="choice"><option>A</option><option selected value="b">B</option></select><img id="missing" src="x.png"><img id="blank"><template id="tpl"><span data-quote="&quot;&amp;&lt;&gt;">nested &amp;&lt;&gt;</span><!-- c --><br></template><svg id="vector"></svg></body></html>"#,
        )));
        let emit_document = document.clone();
        let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document.clone(),
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit_document.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                );
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(bindings.clone());
        assert!(runtime
            .Evaluate(&realm, DOMBootstrapSource(), "browser:dom-webidl")
            .Succeeded());
        let result = runtime.Evaluate(&realm, r#"
            function check(condition, message) { if (!condition) throw new Error(message); }
            check(document.documentElement.tagName === 'HTML' && document.head.tagName === 'HEAD' && document.body.tagName === 'BODY', 'document structure');
            check(document.activeElement === document.body && document.defaultView === globalThis && document.ownerDocument === null && document.textContent === null, 'document properties');
            const box = document.getElementById('box');
            check(box.parentNode === document.body && box.ownerDocument === document && box.namespaceURI === 'http://www.w3.org/1999/xhtml', 'node ownership');
            check(box.textContent === 'onetwothree' && box.nodeValue === null, 'descendant text excludes comments');
            const text = box.firstChild;
            text.data = 'changed';
            check(text.nodeValue === 'changed' && box.textContent === 'changedtwothree', 'character data mutation');
            box.nodeValue = 'ignored';
            check(box.textContent === 'changedtwothree', 'element nodeValue setter');
            box.textContent = 'new';
            check(box.firstChild === box.lastChild && box.firstChild.parentNode === box && box.innerHTML === 'new', 'replace child text');
            const control = document.getElementById('check');
            check(control.checked === true && control.value === 'seed', 'initial input state');
            control.checked = false; control.value = 'changed value';
            check(control.checked === false && control.hasAttribute('checked') && control.value === 'changed value' && control.getAttribute('value') === 'seed', 'live control state differs from attribute');
            const area = document.getElementById('area'), choice = document.getElementById('choice');
            check(area.value === 'initial' && choice.value === 'b', 'initial textarea/select');
            area.value = 'edited'; choice.value = 'chosen';
            check(area.value === 'edited' && choice.value === 'chosen' && area.textContent === 'initial', 'live textarea/select state');
            const missing = document.getElementById('missing'), blank = document.getElementById('blank');
            check(missing.complete === false && missing.naturalWidth === 0 && missing.naturalHeight === 0 && missing.currentSrc === 'x.png' && blank.complete === true, 'unloaded images');
            const template = document.getElementById('tpl');
            check(template.content.nodeType === 11 && template.content.ownerDocument !== document && template.content.ownerDocument.defaultView === null && template.content.ownerDocument === template.content.firstChild.ownerDocument && template.textContent === '', 'template ownership');
            check(template.innerHTML === '<span data-quote="&quot;&amp;&lt;&gt;">nested &amp;&lt;&gt;</span><!-- c --><br>', 'template serialization');
            check(template.outerHTML === '<template id="tpl"><span data-quote="&quot;&amp;&lt;&gt;">nested &amp;&lt;&gt;</span><!-- c --><br></template>', 'outerHTML serializes the element and template contents');
            check(document.getElementById('vector').outerHTML === '<svg id="vector"></svg>', 'SVG outerHTML serialization');
            check(document.getElementById('vector').namespaceURI === 'http://www.w3.org/2000/svg', 'SVG namespace');
            box.setAttribute('rounded', 1.23456789); box.setAttribute('scientific', 1000000); box.setAttribute('large-fixed', 100000); box.setAttribute('infinity', Infinity);
            check(box.getAttribute('rounded') === '1.23457' && box.getAttribute('scientific') === '1e+06' && box.getAttribute('large-fixed') === '100000' && box.getAttribute('infinity') === 'Infinity', 'source number formatting');
        "#, "properties.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        let check_id = {
            let mut owner = document.borrow_mut();
            owner.GetDocumentMut().SetImageResource(
                "x.png".into(),
                dom::ImageResourceMetadata {
                    id: 1,
                    natural_width: 17.0,
                    natural_height: 11.0,
                    ..Default::default()
                },
            );
            let tree = owner.GetDocument();
            tree.Node(tree.FindElementByIdInTreeScope(tree.Root(), "check").unwrap())
                .Id()
        };
        bindings.borrow_mut().SetFocusedNode(Some(check_id));
        let result = runtime.Evaluate(&realm,
            "check(document.activeElement === control && missing.complete && missing.naturalWidth === 17 && missing.naturalHeight === 11, 'focused node and loaded image')", "properties.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
    }

    #[test]
    fn snapshot_collection_reads_borrow_fixed_ids_without_copying() {
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML("<body></body>")));
        let bindings = DOMJavaScriptBindings::new(document, Box::new(|_| {}));
        let snapshot = NodeCollection {
            root: 0,
            kind: "snapshot".into(),
            query: String::new(),
            snapshot: (1..=1024).collect(),
            membership_cache: RefCell::new(None),
        };
        for _ in 0..16 {
            let nodes = bindings.collection_nodes(&snapshot);
            assert!(
                matches!(nodes, CollectionNodes::Borrowed(_)),
                "immutable snapshot must not materialize N ids per read"
            );
            assert_eq!(nodes.as_ptr(), snapshot.snapshot.as_ptr());
            assert_eq!(nodes.len(), 1024);
            assert_eq!(nodes[0], 1);
            assert_eq!(nodes[1023], 1024);
        }
        let live = NodeCollection {
            root: u64::MAX,
            kind: "children".into(),
            query: String::new(),
            snapshot: vec![7],
            membership_cache: RefCell::new(None),
        };
        assert!(
            matches!(bindings.collection_nodes(&live),CollectionNodes::Owned(ref nodes) if nodes.is_empty()),
            "live collection must recompute, never consume a fixed snapshot"
        );
    }
    #[test]
    fn snapshot_iterator_retains_detached_ids_and_sticky_done() {
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
            "<main id=root><p id=a></p><p id=b></p></main>",
        )));
        let emit = document.clone();
        let host = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document,
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                );
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(host);
        assert!(runtime
            .Evaluate(&realm, DOMBootstrapSource(), "dom-webidl")
            .Succeeded());
        let result=runtime.Evaluate(&realm,r#"
            const root=document.getElementById('root'), snap=root.querySelectorAll('p'), live=root.children;
            const a=snap[0],b=snap[1],iter=snap[Symbol.iterator]();
            if(iter.next().value!==a)throw Error('first iterator id');
            root.removeChild(a);root.removeChild(b);
            if(live.length!==0 || snap.length!==2 || snap.item(0)!==a || snap[1]!==b)throw Error('detached snapshot');
            if(iter.next().value!==b || !iter.next().done)throw Error('detached iterator');
            root.appendChild(a);root.appendChild(b);root.appendChild(document.createElement('p'));
            if(live.length!==3 || !iter.next().done || snap.length!==2)throw Error('done or live snapshot');
            if(Array.from(snap).map(n=>n.id).join('|')!=='a|b')throw Error('snapshot iterable order');
            // Only the static list retains this removed node. A native ID is
            // insufficient: StaticNodeList::Trace must preserve its wrapper.
            const retained=(()=>{
                const p=document.createElement('p');p.authorState=42;root.appendChild(p);
                const list=root.querySelectorAll('p:last-child');p.remove();return list;
            })();
            for(let i=0;i<40000;i++){const cycle={};cycle.self=cycle;}
            if(retained.length!==1 || retained[0].authorState!==42)throw Error('snapshot wrapper lifetime');
        "#,"snapshot.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
    }

    #[test]
    fn live_membership_cache_reuses_only_matching_arena_revision_and_reads_fresh_names() {
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
            "<main><p class=one id=a></p><p id=b></p></main>",
        )));
        let bindings = DOMJavaScriptBindings::new(document.clone(), Box::new(|_| {}));
        let collection = NodeCollection {
            root: 1,
            kind: "getElementsByClassName".into(),
            query: "one".into(),
            snapshot: vec![],
            membership_cache: RefCell::new(None),
        };
        let CollectionNodes::Shared(first) = bindings.collection_nodes(&collection) else {
            panic!("cacheable live membership")
        };
        let CollectionNodes::Shared(second) = bindings.collection_nodes(&collection) else {
            panic!("repeat cacheable live membership")
        };
        assert!(Rc::ptr_eq(&first, &second));
        assert_eq!(first.len(), 1);
        {
            let mut owner = document.borrow_mut();
            let tree = owner.GetDocumentMut();
            let root = tree.Root();
            let index = tree.FindElementByIdInTreeScope(root, "b").unwrap();
            tree.SetAttribute(
                index,
                DOMAttribute {
                    local_name: "class".into(),
                    value: "one".into(),
                    ..Default::default()
                },
            );
        }
        let CollectionNodes::Shared(third) = bindings.collection_nodes(&collection) else {
            panic!("updated cacheable membership")
        };
        assert!(!Rc::ptr_eq(&first, &third));
        assert_eq!(third.len(), 2);
        assert_eq!(first.len(), 1);
        {
            let mut owner = document.borrow_mut();
            let tree = owner.GetDocumentMut();
            let root = tree.Root();
            let a = tree.FindElementByIdInTreeScope(root, "a").unwrap();
            tree.Remove(a);
        }
        assert_eq!(bindings.collection_nodes(&collection).len(), 1);
        let mut other = html_parser::html_parser::ParseHTML(
            "<main><p class=one></p><p class=one></p><p class=one></p></main>",
        );
        document.borrow_mut().SwapDocument(other.GetDocumentMut());
        assert_eq!(
            bindings.collection_nodes(&collection).len(),
            3,
            "arena identity must prevent cross-document ID reuse"
        );
        document.borrow_mut().SwapDocument(other.GetDocumentMut());
        assert_eq!(
            bindings.collection_nodes(&collection).len(),
            1,
            "restored arena must recompute after foreign cache publication"
        );
    }
    #[test]
    fn live_membership_cache_preserves_mutation_between_reads_iterators_and_argument_coercion() {
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
            "<main id=root><p id=a name=first class=one></p><p id=b></p></main>",
        )));
        let emit = document.clone();
        let host = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document,
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                );
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(host);
        assert!(runtime
            .Evaluate(&realm, DOMBootstrapSource(), "dom-webidl")
            .Succeeded());
        let result=runtime.Evaluate(&realm,r#"
        function check(ok,message){if(!ok)throw Error(message)}
        const root=document.getElementById('root'),a=document.getElementById('a'),b=document.getElementById('b');
        const kids=root.children,tags=root.getElementsByTagName('P'),classes=root.getElementsByClassName('one');
        const snap=root.querySelectorAll('p'),nodes=root.childNodes;
        check(kids.length===2 && tags.length===2 && classes.length===1,'warm memberships');
        root.removeChild(a);check(kids.item(0)===b && kids.length===1 && classes.length===0,'remove between length/item');
        root.insertBefore(a,b);check(kids.item(0)===a && tags.item(1)===b,'insert current order');
        const iterator=kids[Symbol.iterator]();check(iterator.next().value===a,'iterator first');
        root.removeChild(b);const c=document.createElement('p');c.id='c';root.appendChild(c);
        check(iterator.next().value===c && iterator.next().done,'iterator membership mutation');
        root.appendChild(b);check(iterator.next().done,'sticky completed iterator');
        check(kids.item({valueOf(){root.removeChild(a);return 0;}})===c,'argument coercion changes membership before item');
        c.setAttribute('name','fresh');check(kids.namedItem('fresh')===c,'fresh name');
        c.setAttribute('name','new');check(kids.namedItem('fresh')===null && kids.namedItem('new')===c,'name changed after warm lookup');
        check(kids.namedItem({toString(){c.id='coerced';return 'coerced'}})===c,'name coercion side effect');
        b.className='one';check(classes.length===1 && classes[0]===b,'class change invalidation');
        const fragment=document.createDocumentFragment();fragment.appendChild(c);
        check(kids.length===1 && fragment.children.item(0)===c,'reparent roots');
        fragment.appendChild(document.createTextNode('text'));check(fragment.childNodes.length===2,'text child membership');
        // getElementsByTagName is an Element/Document operation, not a
        // DocumentFragment member. Warm the detached Element's live collection
        // and retain the original two-descendant assertion through ParentNode.
        const detachedTags=c.getElementsByTagName('P');check(detachedTags.length===0,'warm detached membership');
        c.appendChild(a);check(tags.length===1 && detachedTags.length===1 && fragment.querySelectorAll('p').length===2,'detached subtree insertion');
        check(snap.length===2 && snap[0]===a && snap[1]===b,'fixed snapshot identity retains detached nodes');
        root.textContent='new';check(kids.length===0 && nodes.length===1 && nodes[0].nodeType===3,'text replacement');
        let coercion=false;try{kids.item({valueOf(){throw Error('coercion')}})}catch(e){coercion=e.message==='coercion'}
        check(coercion,'coercion exception is not suppressed');
    "#,"live-membership-cache.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
    }

    // Insert in existing DOM binding tests. All existing mutation assertions retained.
    #[test]
    fn collection_webidl_receiver_conversion_exceptions_and_prototype_semantics() {
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
            "<main id=root><p id=a></p><p id=b></p></main>",
        )));
        let emit = document.clone();
        let host = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document,
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                );
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(host);
        assert!(runtime
            .Evaluate(&realm, DOMBootstrapSource(), "dom-webidl")
            .Succeeded());
        let result=runtime.Evaluate(&realm,r#"
        function check(ok,label){if(!ok)throw Error(label)}
        function typeError(run,label){let seen=false;try{run()}catch(e){seen=e instanceof TypeError}check(seen,label)}
        const root=document.getElementById('root'),a=document.getElementById('a'),b=document.getElementById('b');
        const live=root.children, snap=root.querySelectorAll('p');
        const htmlItem=HTMLCollection.prototype.item,nodeItem=NodeList.prototype.item,named=HTMLCollection.prototype.namedItem;
        check(live.item===htmlItem && live.item===live.item && snap.item===nodeItem && htmlItem!==nodeItem,'per-interface prototype identity');
        check(htmlItem.name==='item' && htmlItem.length===1 && named.name==='namedItem' && named.length===1,'method descriptors');
        check(!Object.hasOwn(htmlItem,'prototype') && !Object.hasOwn(live,'item'),'nonconstructor prototype method');
        typeError(()=>Reflect.construct(Object, [], htmlItem),'operation as newTarget');
        const d=Object.getOwnPropertyDescriptor(HTMLCollection.prototype,'item');check(d.writable && d.configurable && d.enumerable,'prototype method attributes');
        let coerced=0;const bad={valueOf(){coerced++;return 0},toString(){coerced++;return 'a'}};
        typeError(()=>htmlItem(bad),'detached receiver');
        typeError(()=>htmlItem.call(snap,bad),'wrong interface');
        typeError(()=>nodeItem.call(live,bad),'opposite wrong interface');
        typeError(()=>htmlItem.call(Object.create(HTMLCollection.prototype),bad),'prototype impostor');
        typeError(()=>named.call(snap,bad),'named wrong interface');
        check(coerced===0,'receiver errors precede argument coercion');
        typeError(()=>live.item(),'required item argument');typeError(()=>live.namedItem(),'required named argument');
        for(const value of [0,0.9,'0',null,undefined,NaN,Infinity,-Infinity,4294967296,-4294967296])check(live.item(value)===a,'unsigned long conversion '+value);
        check(live.item(4294967297)===b && live.item(-1)===null,'modulo and negative wrap');
        typeError(()=>live.item(1n),'BigInt ToNumber');typeError(()=>live.item(Symbol('index')),'Symbol ToNumber');
        let seenHint='';check(live.namedItem({[Symbol.toPrimitive](hint){seenHint=hint;b.id='fresh';return 'fresh'}})===b && seenHint==='string','DOMString hint and mutation');
        typeError(()=>live.namedItem(Symbol('name')),'primitive symbol DOMString');
        typeError(()=>live.namedItem({[Symbol.toPrimitive](){return Symbol('name')}}),'object symbol DOMString');
        let error=false;try{live.item({valueOf(){throw Error('coercion')}})}catch(e){error=e.message==='coercion' && e.stack.includes('collection-webidl.js')}
        check(error,'coercion failure and user source stack');
        const oldString=String;globalThis.String=()=>{throw Error('must not replace IDL intrinsic')};
        try{check(live.namedItem({toString(){return 'fresh'}})===b,'captured original String')}finally{globalThis.String=oldString}
        HTMLCollection.prototype.item=function(){return 'overridden'};
        check(live.item(0)==='overridden','prototype override');HTMLCollection.prototype.item=htmlItem;
        Object.defineProperty(live,'item',{value:()=>17,configurable:true});check(live.item(0)===17,'own override');delete live.item;
        Object.defineProperty(HTMLCollection.prototype,'item',{get(){throw Error('prototype getter')},configurable:true});
        let getter=false;try{live.item}catch(e){getter=e.message==='prototype getter' && e.stack.includes('collection-webidl.js')}
        check(getter,'Reflect getter error');Object.defineProperty(HTMLCollection.prototype,'item',d);
        let primitiveCalls=0;check(live.item({valueOf(){primitiveCalls++;root.removeChild(a);return 0}})===b && primitiveCalls===1,'coercion before membership lookup once');
        check(snap.item(0)===a && snap.item(1)===b,'fixed snapshot ID retention after coercion mutation');
    "#,"collection-webidl.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
    }

    #[test]
    fn form_collection_named_controls_and_radio_list_stay_live() {
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
            "<form id=search><input name=q><input name=action><input type=image>\
             <input type=radio name=color value=r checked><input type=radio name=color value=b>\
             <img name=logo></form><input name=outside form=search>",
        )));
        let emit_document = document.clone();
        let host = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document,
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit_document.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                );
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(host);
        let bootstrap = runtime.Evaluate(&realm, DOMBootstrapSource(), "dom-webidl");
        assert!(bootstrap.Succeeded(), "{:?}", bootstrap.exception);
        let result = runtime.Evaluate(&realm, r#"
            function check(ok, label) { if (!ok) throw new Error(label); }
            const f = document.getElementById('search'), e = f.elements, q = e[0];
            check(document.forms.search === f && f.q === q && e.q === q && f[0] === q, 'lookup');
            check(Object.hasOwn(f, 'q') && !Object.keys(f).includes('q'), 'named descriptor');
            check(f.action === e[1] && f.length === 5 && f.outside === f[4], 'form owner');
            check(f.logo === document.images[0] && e.logo === undefined, 'image fallback');
            const group = f.color;
            check(group instanceof RadioNodeList && group === e.namedItem('color'), 'live identity');
            check(group.length === 2 && group.value === 'r', 'initial value');
            group.value = 'b';
            check(!group[0].checked && group[1].checked && group.value === 'b', 'radio write');
            group[1].remove();
            check(group.length === 1 && f.color === group[0], 'single match');
            q.name = 'newName';
            check(f.q === q && e.q === undefined && f.newName === q, 'past name');
            q.remove();
            f.appendChild(q);
            check(f.q === undefined && f.newName === q, 'disassociation');
        "#, "form-collection.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
    }

    #[test]
    fn selectors_and_collections_keep_live_identity_and_snapshot_semantics() {
        let document = Rc::new(RefCell::new(html_parser::html_parser::ParseHTML(
            "<main id=root><p id=a name=first class='one two'>text</p><!--comment--><p id=b class=two></p><section><span class=leaf></span></section><input id=field placeholder=hint><svg viewBox='0 0 10 10'><linearGradient id='gradient'/></svg></main>",
        )));
        let emit_document = document.clone();
        let host = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document,
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit_document.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                );
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(host);
        let bootstrap = runtime.Evaluate(&realm, DOMBootstrapSource(), "dom-webidl");
        assert!(bootstrap.Succeeded(), "{:?}", bootstrap.exception);
        let result = runtime.Evaluate(&realm,r#"
            function check(value,label){if(!value)throw Error(label)}
            const root=document.querySelector('#root'), a=root.querySelector('p.one'), b=root.querySelector('#b');
            check(root === document.getElementById('root') && root.querySelector('#root') === null,'query excludes receiver');
            check(a.matches('main > p.one.two:first-child') && b.matches('p + p:nth-child(2)') && b.closest('main') === root,'combinators');
            check(root.matches(':has(> section)') && root.matches(':has(> section .leaf)') && !root.matches(':has(> .leaf)') && root.matches(':has(.leaf)'),'has source traversal');
            check(a.matches(':is(#a,.absent):not(.absent):where(p)') && !a.matches('p::before'),'selector lists and pseudo');
            check(document.querySelector(':root') === document.documentElement,'document root');
            const detached=document.createElement('div');check(!detached.matches(':root') && detached.matches(':first-child') && detached.matches(':last-child'),'detached source semantics');
            const field=document.getElementById('field');field.value='live';check(!field.matches(':placeholder-shown'),'placeholder reads live control value');field.setAttribute('value','attribute');check(!field.matches(':placeholder-shown'),'placeholder attribute');
            const svg=document.querySelector('svg');check(svg.matches('[viewBox]') && svg.matches('[viewbox]'),'SVG attribute selectors normalize in HTML documents');
            check(document.querySelector('linearGradient').id === 'gradient' && document.querySelector('lineargradient').id === 'gradient','SVG type selectors normalize in HTML documents');
            const live=root.children, childNodes=root.childNodes;
            check(live instanceof HTMLCollection && childNodes instanceof NodeList && root.children === live && root.childNodes === childNodes,'live identity and prototypes');
            check(live.length === 5 && childNodes.length === 6 && childNodes[1].nodeType === 8,'children node kinds');
            check(live.item(0.9) === a && live.item(-1) === null && live.namedItem('first') === a && live.namedItem('') === null,'collection methods');
            const snapshot=root.querySelectorAll('p'), tags=root.getElementsByTagName('P'), classes=root.getElementsByClassName('one two');
            check(snapshot instanceof NodeList && snapshot.length === 2 && tags.length === 2 && classes.length === 1,'query collections');
            let visits=0;Array.prototype.forEach.call(snapshot,()=>visits++);
            check(visits===2 && (0 in snapshot) && !(2 in snapshot),'host indices participate in HasProperty');
            check(Array.prototype.map.call(snapshot,n=>n.id).join(',')==='a,b','array methods traverse host collection');
            check(root.getElementsByTagName('P') === tags && root.querySelectorAll('p') !== snapshot,'cache and snapshots');
            const scripts=document.scripts, script=document.createElement('script');script.id='live-script';
            check(scripts instanceof HTMLCollection && scripts === document.scripts && scripts.length === 0,'document scripts collection');
            root.appendChild(script);
            check(scripts.length === 1 && scripts[0] === script && scripts.namedItem('live-script') === script,'document scripts insertion');
            root.removeChild(script);check(scripts.length === 0,'document scripts removal');
            check(document.images !== document.getElementsByTagName('img') && document.forms !== document.getElementsByTagName('form') && document.plugins === document.embeds,'document collection filters');
            check(document.images === document.images && document.forms === document.forms,'document collection identity');
            const added=document.createElement('p');added.className='one two';root.appendChild(added);
            check(live.length === 6 && tags.length === 3 && classes.length === 2 && snapshot.length === 2,'live mutation');
            root.removeChild(a);check(snapshot[0] === a && tags.length === 2 && classes.length === 1,'snapshot retains detached node');
            const iterator=live[Symbol.iterator]();check(iterator[Symbol.iterator]() === iterator,'iterator identity');
            while(!iterator.next().done){}
            root.appendChild(a);check(iterator.next().done,'iterator remains done');
            check(Array.from(live).length === live.length && Array.from(snapshot).length === 2,'iterability');
            const fragment=document.createDocumentFragment();fragment.appendChild(document.createElement('aside'));
            check(fragment.querySelector('aside') === fragment.firstChild && fragment.children.length === 1,'fragment query');
            const clone=root.cloneNode(true);check(clone !== root && clone.children.length === root.children.length && clone.querySelector('p') !== root.querySelector('p'),'deep clone');
            const shallow=a.cloneNode(false);check(shallow.childNodes.length === 0 && shallow.className === a.className,'shallow clone');
            const text=document.createTextNode('text'), comment=document.createComment('note');
            fragment.insertBefore(text,fragment.firstChild);fragment.appendChild(comment);check(fragment.firstChild === text && fragment.lastChild === comment,'create and insert node kinds');
            let invalid=false;try{root.appendChild(root)}catch(e){invalid=e instanceof DOMException && e.name==='HierarchyRequestError'}check(invalid && root.parentNode !== null,'invalid cycle');
            a.style.setProperty('color','red');a.style.setProperty('color','blue','important');check(a.getAttribute('style') === 'color: blue !important;' && a.style.getPropertyValue('color') === 'blue','inline style');
            check('transform' in a.style && 'perspective' in a.style && !('notARealProperty' in a.style),'CSS declaration named properties');
            const separate=document.implementation.createHTMLDocument('title');check(separate.defaultView === null && separate.head.firstChild.textContent === 'title' && !separate.hasFocus(),'detached document');
            a.className='one\u000btwo';check(!a.matches('.one.two[class~=two]') && root.getElementsByClassName('one\u000btwo').length >= 1 && !a.matches('\u00a0p'),'source CSS and HTML whitespace sets');
            true
        "#,"collections.js");
        assert!(result.Succeeded(), "{:?}", result.exception);
        assert_eq!(
            result
                .value
                .Implementation::<javascript::quickjs_javascript_runtime::JsValue>()
                .unwrap()
                .as_boolean(),
            Some(true)
        );
    }

    #[test]
    fn bootstrap_dom_script_mutation_is_synchronously_visible() {
        let document = Rc::new(RefCell::new(DOM::new()));
        let input_id = {
            let mut owner = document.borrow_mut();
            let tree = owner.GetDocumentMut();
            let root = tree.Root();
            let html = tree.CreateElementDefault(DOMNamespace::kHTML, "html".into());
            tree.AppendChild(root, html);
            let body = tree.CreateElementDefault(DOMNamespace::kHTML, "body".into());
            tree.AppendChild(html, body);
            let input = tree.CreateElementDefault(DOMNamespace::kHTML, "input".into());
            tree.SetAttribute(
                input,
                DOMAttribute {
                    local_name: "id".into(),
                    value: "kw".into(),
                    ..Default::default()
                },
            );
            tree.AppendChild(body, input);
            tree.Node(input).Id()
        };
        let emit_document = document.clone();
        let host = Rc::new(RefCell::new(DOMJavaScriptBindings::new(
            document.clone(),
            Box::new(move |mutation| {
                ApplyDOMMutations(
                    emit_document.borrow_mut().GetDocumentMut(),
                    std::slice::from_ref(mutation),
                );
            }),
        )));
        let mut runtime = QuickJsJavaScriptRuntime::new();
        let realm = runtime.CreateRealm(host);
        let bootstrap = runtime.Evaluate(&realm, DOMBootstrapSource(), "browser:dom-webidl");
        assert!(bootstrap.Succeeded(), "{:?}", bootstrap.exception);
        let script = runtime.Evaluate(
            &realm,
            "const field = document.getElementById('kw');\
             field.className = 'night';\
             document instanceof Document && field instanceof HTMLInputElement && field.getAttribute('class') === 'night'",
            "page.js",
        );
        assert!(script.Succeeded(), "{:?}", script.exception);
        assert_eq!(
            script
                .value
                .Implementation::<javascript::quickjs_javascript_runtime::JsValue>()
                .unwrap()
                .as_boolean(),
            Some(true)
        );
        let owner = document.borrow();
        let tree = owner.GetDocument();
        let input = tree.FindNodeById(input_id).unwrap();
        assert_eq!(
            tree.Node(input).FindAttribute("class").unwrap().value,
            "night"
        );
    }
