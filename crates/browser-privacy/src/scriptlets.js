function setConstant(chain, raw) {
    const values = {
        undefined: undefined, null: null, true: true, false: false, '': '',
        noopFunc() {}, trueFunc() { return true; }, falseFunc() { return false; },
        emptyArr: [], emptyObj: {},
    };
    let value;
    if (Object.hasOwn(values, raw)) value = values[raw];
    else if (/^\d{1,5}$/.test(raw)) value = Number(raw);
    else return;
    const trap = (owner, path) => {
        const dot = path.indexOf('.');
        const key = dot < 0 ? path : path.slice(0, dot);
        const old = Object.getOwnPropertyDescriptor(owner, key);
        if (dot < 0) {
            if (!old || old.configurable)
                Object.defineProperty(owner, key, { enumerable: true, get: () => value, set() {} });
            return;
        }
        const rest = path.slice(dot + 1);
        let current = owner[key];
        if (current instanceof Object) return trap(current, rest);
        if (old && !old.configurable) return;
        Object.defineProperty(owner, key, {
            configurable: true, enumerable: true,
            get: () => current,
            set(next) {
                // Another rule may watch a different part of the same object.
                old?.set?.call(owner, next);
                current = next;
                if (next instanceof Object) trap(next, rest);
            },
        });
    };
    trap(window, chain);
}
function abortOnPropertyRead(chain) {
    const keys = chain.split('.');
    const last = keys.pop();
    let owner = window;
    for (const key of keys) {
        owner = owner[key];
        if (!(owner instanceof Object)) return;
    }
    Object.defineProperty(owner, last, {
        get() { throw new ReferenceError(last); },
        set() {},
    });
}
function abortOnPropertyWrite(chain) {
    const keys = chain.split('.');
    const last = keys.pop();
    let owner = window;
    for (const key of keys) {
        owner = owner[key];
        if (!(owner instanceof Object)) return;
    }
    Object.defineProperty(owner, last, {
        get: () => undefined,
        set() { throw new ReferenceError(last); },
    });
}
function noSetTimeoutIf(needle) {
    if (!needle) return;
    window.setTimeout = new Proxy(window.setTimeout, {
        apply(target, self, args) {
            if (String(args[0]).includes(needle)) args[0] = () => {};
            return Reflect.apply(target, self, args);
        },
    });
}
// The argument matches the player only while it shows an ad.
function skipPlayerAds(selector) {
    if (!selector) return;
    const hidden = new WeakMap();
    const look = ({ target }) => {
        if (!(target instanceof HTMLVideoElement)) return;
        if (!target.closest(selector)) {
            // The player uses the same element for the video itself.
            if (hidden.has(target)) target.style.opacity = hidden.get(target);
            hidden.delete(target);
            return;
        }
        if (!hidden.has(target)) hidden.set(target, target.style.opacity);
        target.style.opacity = '0';
        const end = target.duration - 0.1;
        if (Number.isFinite(end) && target.currentTime < end - 0.1) target.currentTime = end;
    };
    for (const type of ['loadedmetadata', 'durationchange', 'playing', 'timeupdate', 'emptied'])
        document.addEventListener(type, look, true);
}

const calls = {
    'set-constant': setConstant,
    'abort-on-property-read': abortOnPropertyRead,
    'abort-on-property-write': abortOnPropertyWrite,
    'no-setTimeout-if': noSetTimeoutIf,
    'skip-player-ads': skipPlayerAds,
};
const hostOf = (origin) => {
    try { return new URL(origin).hostname; } catch { return ''; }
};
const host = location.hostname || hostOf(self.origin);
const parents = location.ancestorOrigins;
const site = parents.length ? hostOf(parents[parents.length - 1]) : host;
// "name.*" accepts one or two labels as the suffix, without a suffix list.
const matches = (name) => name.endsWith('.*')
    ? new RegExp(`(^|\\.)${name.slice(0, -2).replaceAll('.', '\\.')}(\\.[^.]+){1,2}$`).test(host)
    : host === name || host.endsWith('.' + name);
if (host && !allowed.includes(site)) {
    for (const { on, off, name, args } of rules) {
        if (!on.some(matches) || off.some(matches)) continue;
        try { calls[name](...args); } catch { /* One rule must not stop the others. */ }
    }
}