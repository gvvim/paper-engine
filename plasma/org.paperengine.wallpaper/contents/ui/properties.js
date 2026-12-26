.pragma library

// Overrides are stored by wallpaper folder name, so they also apply inside playlists.
function wallpaperKey(id) {
    return String(id || "").split(":").slice(1).join(":");
}

function parse(json) {
    try {
        return JSON.parse(json || "{}") || {};
    } catch (e) {
        return {};
    }
}

// Evaluates a property condition such as "a.value && !(b.value == 1)" without running it
// as code, because conditions come from downloaded wallpapers. Anything it cannot read
// counts as visible. Conditions ending in "? ... : ..." only use the part before the "?".
function visible(condition, values) {
    if (!condition)
        return true;
    const tokens = condition.match(/===|!==|==|!=|<=|>=|&&|\|\||[()!<>?]|"[^"]*"|'[^']*'|-?\d+(?:\.\d+)?(?![\w.])|[\w$.]+|\S/g) || [];
    let i = 0;

    function primary() {
        const t = tokens[i++];
        if (t === "!")
            return !primary();
        if (t === "(") {
            const v = or();
            if (tokens[i++] !== ")")
                throw "expected )";
            return v;
        }
        if (t === undefined)
            throw "unexpected end";
        if (t[0] === '"' || t[0] === "'")
            return t.slice(1, -1);
        if (t === "true" || t === "false")
            return t === "true";
        if (/^-?\d+(\.\d+)?$/.test(t))
            return Number(t);
        if (t.endsWith(".value"))
            return values[t.slice(0, -6)];
        throw "unknown " + t;
    }

    function comparison() {
        const a = primary();
        const op = tokens[i];
        if (!["===", "!==", "==", "!=", "<=", ">=", "<", ">"].includes(op))
            return a;
        i++;
        const b = primary();
        switch (op) {
        case "===": return a === b;
        case "!==": return a !== b;
        case "==": return a == b;
        case "!=": return a != b;
        case "<=": return a <= b;
        case ">=": return a >= b;
        case "<": return a < b;
        default: return a > b;
        }
    }

    function and() {
        let v = comparison();
        while (tokens[i] === "&&") {
            i++;
            const r = comparison();
            v = v && r;
        }
        return v;
    }

    function or() {
        let v = and();
        while (tokens[i] === "||") {
            i++;
            const r = and();
            v = v || r;
        }
        return v;
    }

    try {
        const v = or();
        return i < tokens.length && tokens[i] !== "?" ? true : !!v;
    } catch (e) {
        return true;
    }
}

function mergedValues(definitions, base, overrides) {
    const values = {};
    for (const k in definitions)
        values[k] = definitions[k].value;
    return Object.assign(values, base, overrides);
}

// Pages put "file:///" in front of file values and expect them percent-encoded.
function pagePath(path) {
    const p = String(path || "");
    return p.startsWith("/") ? p.slice(1).split("/").map(encodeURIComponent).join("/") : p;
}

// Pages also read the definition itself, such as a slider's range or a combo's options.
function forPage(definitions, base, overrides) {
    const values = mergedValues(definitions, base, overrides);
    const out = {};
    for (const k in values) {
        const def = definitions[k] || {};
        const isPath = def.type === "file" || def.type === "directory";
        if (values[k] === undefined && !isPath)
            continue;
        out[k] = Object.assign({}, def, { value: isPath ? pagePath(values[k]) : values[k] });
    }
    return out;
}
