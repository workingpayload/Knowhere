// Runs in an isolated world. Pages cannot see its variables or its binding.
(() => {
    const send = globalThis.BINDING;
    const web = /^https?:$/.test(location.protocol);
    if (!send || (!web && !/^https?:/.test(self.origin))) return;
    const url = (web ? location.origin : self.origin) + '/';
    const sheet = new CSSStyleSheet();
    const seen = new Set();
    let classes = [], ids = [], procedural = [], except = [];
    let generic = false, timer = 0;

    // Tabs with something that the user entered are not unloaded. Pages that
    // handle keys themselves, like editors, never report an input.
    let edited = false;
    const edit = (event) => {
        if (edited || !event.isTrusted) return;
        if (event.type === 'keydown' && (event.key.length !== 1 || event.key === ' '
            || event.ctrlKey || event.metaKey)) return;
        if (event.type === 'pointerdown'
            && event.composedPath()[0]?.localName !== 'canvas') return;
        edited = true;
        send('edited');
    };
    for (const type of ['input', 'change', 'paste', 'drop', 'keydown', 'pointerdown'])
        addEventListener(type, edit, { capture: true, passive: true });
    addEventListener('pageshow', (event) => {
        if (event.persisted && edited) send('edited');
    });

    const attach = () => {
        if (!document.adoptedStyleSheets.includes(sheet))
            document.adoptedStyleSheets.push(sheet);
    };
    const ask = (first) => send(JSON.stringify({
        url, top: window === window.top, first, except,
        classes: classes.splice(0, 1000), ids: ids.splice(0, 1000),
    }));
    const note = (name, mark, list) => {
        if (!name || name.length > 200 || seen.size >= 20000 || seen.has(mark + name)) return;
        seen.add(mark + name);
        list.push(name);
    };
    const scan = (node) => {
        for (const name of node.classList) note(name, '.', classes);
        note(node.id, '#', ids);
    };

    const steps = {
        'css-selector': (nodes, arg, index) => index === 0
            ? [...document.querySelectorAll(arg)]
            : nodes.flatMap((n) => [...n.querySelectorAll(':scope ' + arg)]),
        'has-text': (nodes, arg) => nodes.filter((n) => n.textContent.includes(arg)),
        'min-text-length': (nodes, arg) =>
            nodes.filter((n) => n.textContent.length >= Number(arg)),
        upward: (nodes, arg) => nodes.map((n) => {
            if (!/^\d+$/.test(arg)) return n.parentElement?.closest(arg);
            for (let i = Math.min(Number(arg), 256); n && i > 0; i--) n = n.parentElement;
            return n;
        }).filter(Boolean),
    };
    const act = (node, action) => {
        switch (action?.type) {
            case undefined: return node.style.setProperty('display', 'none', 'important');
            case 'remove': return node.remove();
            case 'remove-attr': return node.removeAttribute(action.arg);
            case 'remove-class': return node.classList.remove(action.arg);
        }
    };
    const sweep = () => {
        for (const { selector, action } of procedural) {
            try {
                selector
                    .reduce((nodes, step, i) => steps[step.type](nodes, step.arg, i), [])
                    .forEach((node) => act(node, action));
            } catch { /* One bad rule must not stop the others. */ }
        }
    };
    const flush = () => {
        timer = 0;
        attach();
        sweep();
        if (!generic) return;
        while (classes.length || ids.length) ask(false);
    };
    const later = () => { timer ||= setTimeout(flush, 50); };

    globalThis.shieldApply = (reply) => {
        if (reply.css !== undefined) {
            sheet.replaceSync(reply.css);
            ({ procedural, generic, except } = reply);
            attach();
            for (const node of document.querySelectorAll('[class],[id]')) scan(node);
            new MutationObserver((changes) => {
                for (const change of changes) {
                    if (change.type === 'attributes') scan(change.target);
                    for (const node of change.addedNodes) {
                        if (node.nodeType !== Node.ELEMENT_NODE) continue;
                        scan(node);
                        for (const child of node.querySelectorAll('[class],[id]')) scan(child);
                    }
                }
                later();
            }).observe(document, {
                childList: true, subtree: true, attributes: true,
                attributeFilter: ['class', 'id'],
            });
            flush();
        }
        for (const rule of reply.rules) {
            try { sheet.insertRule(rule, sheet.cssRules.length); } catch { /* Unsupported. */ }
        }
    };
    ask(true);
})();
