"use strict";
(() => {
    const [p, sources, initial, live, directions] = JSON.parse(document.getElementById("data").textContent);
    const $ = (id) => document.getElementById(id);
    const v = $("v"), wave = $("wave"), ctx = wave.getContext("2d"), version = $("version");
    const noteInput = $("note");
    const ids = () => p.versions[version.value], scene = (k) => p.scenes[k], kept = () => ids().filter((k) => scene(k).keep);
    for (const name in p.versions)
        version.add(new Option(name, name));
    let active = "original";
    v.src = sources[active].file;
    let { duration, peaks } = sources[active];
    const take = (s) => s.take ?? "original";
    function switchTake(s) {
        if (active === take(s))
            return;
        active = take(s);
        ({ duration, peaks } = sources[active]);
        v.src = sources[active].file;
        span = duration;
        left = 0;
    }
    let selected = kept()[0], span = duration, left = 0, drag, queue = [], stop = Infinity, historyStack = [];
    const current = () => scene(selected), fmt = (t) => t.toFixed(2) + "s";
    const draft = () => JSON.stringify({ scenes: p.scenes, versions: p.versions, notes: p.notes });
    let saved = draft(), revision = initial, busy = false, stale = false;
    const status = $("status"), commit = $("commit");
    function feedback(message) {
        const dirty = draft() !== saved;
        $("undo").disabled = !historyStack.length;
        commit.disabled = busy || stale || !dirty;
        if (live)
            status.textContent = message ?? (stale
                ? "Edit changed on disk · " + (dirty ? "Export your draft before reloading" : "Reload latest")
                : busy ? "Saving…" : dirty ? "Unsaved changes" : "Saved locally · edit.json");
        else
            status.textContent = dirty ? "Unsaved · Export draft and run cutlet apply FILE" : "Portable copy · Use cutlet apply with the exported draft";
    }
    const payload = () => JSON.stringify({ base: revision, ...JSON.parse(draft()) });
    if (live) {
        commit.hidden = $("reload").hidden = false;
        $("review").href = "review";
        $("reload").onclick = () => location.reload();
        commit.onclick = async () => {
            const submitted = draft();
            busy = true;
            feedback();
            try {
                const res = await fetch("save", { method: "POST", headers: { "Content-Type": "application/json" }, body: payload() });
                if (!res.ok)
                    throw Error(await res.text());
                revision = (await res.json()).revision;
                saved = submitted;
                busy = false;
                feedback(submitted === draft() ? "Saved locally · Run cutlet render to update masters" : undefined);
            }
            catch (e) {
                busy = false;
                feedback("Save unconfirmed · " + e);
            }
        };
        let report;
        $("handoff").hidden = false;
        setInterval(async () => {
            const before = revision;
            try {
                const state = await (await fetch("state")).json();
                if (busy || before !== revision)
                    return;
                if (state.revision !== revision) {
                    stale = true;
                    feedback();
                }
                if (report !== undefined && report !== state.report)
                    $("review").textContent = "New screening ↗";
                report = state.report;
            }
            catch {
                if (!busy)
                    feedback("Server unavailable · Keep this tab open or export a draft");
            }
        }, 4000);
    }
    window.onbeforeunload = e => {
        if (busy || saved !== draft() || noteInput.value) {
            e.preventDefault();
            e.returnValue = true;
        }
    };
    v.onerror = () => feedback("Preview unavailable · Reload latest or rebuild the player");
    function snapshot() {
        historyStack.push(JSON.stringify([JSON.parse(draft()), selected, version.value]));
        if (historyStack.length > 60)
            historyStack.shift();
    }
    function button(parent, label, action) {
        let el = document.createElement("button");
        el.textContent = label;
        el.onclick = action;
        parent.append(el);
        return el;
    }
    function seek(t) {
        queue = [];
        v.pause();
        v.currentTime = t;
    }
    function focusScene(id, t = scene(id).start) {
        selected = id;
        switchTake(current());
        seek(t);
        center(t);
        refresh();
    }
    function center(t) {
        left = Math.max(0, Math.min(duration - span, t - span / 2));
    }
    version.onchange = () => {
        const playing = !v.paused;
        const id = kept().includes(selected) ? selected : kept()[0] || ids()[0];
        const at = id === selected ? v.currentTime : scene(id).start;
        focusScene(id, at);
        if (playing && kept().length) {
            play(kept().slice(kept().indexOf(id)));
            if (at >= current().start && at < current().end)
                v.currentTime = at;
        }
    };
    $("undo").onclick = () => {
        if (!historyStack.length)
            return;
        let [old, id, name] = JSON.parse(historyStack.pop());
        Object.assign(p, old);
        version.value = name;
        focusScene(id);
    };
    function refresh() {
        feedback();
        $("here").disabled = !current().keep;
        const rows = $("rows");
        rows.replaceChildren();
        $("stats").textContent =
            kept().length +
                " kept / " +
                fmt(kept().reduce((n, id) => n + scene(id).end - scene(id).start, 0));
        for (const id of ids()) {
            let s = scene(id), row = document.createElement("div");
            row.className = "row" + (s.keep ? "" : " off");
            rows.append(row);
            let item = button(row, s.text || s.intent || s.reason, () => focusScene(id));
            if (id === selected)
                item.className = "active";
            let label = document.createElement("small");
            label.textContent =
                take(s) + " · " + id + " · " + fmt(s.start) + " – " + fmt(s.end) + " · " + s.reason;
            item.prepend(label);
            button(row, s.keep ? "Cut" : "Restore", () => {
                snapshot();
                s.keep = !s.keep;
                focusScene(id);
            });
        }
        let form = $("form");
        form.replaceChildren();
        for (let [field, name] of Object.entries({
            start: "In",
            end: "Out",
            gain: "Gain dB",
            zoom: "Zoom",
            title: "On-screen title",
            intent: "Visual direction",
        })) {
            let key = field;
            let label = document.createElement("label"), input = document.createElement("input");
            label.textContent = name;
            if (typeof current()[key] === "number") {
                input.type = "number";
                input.step = ".01";
            }
            else
                label.className = "grow";
            input.value = String(current()[key]);
            input.onchange = () => {
                snapshot();
                let s = current(), val = input.type === "number" ? +input.value : input.value;
                if (key === "start")
                    val = Math.max(0, Math.min(s.end - 0.2, +val));
                if (key === "end")
                    val = Math.min(duration, Math.max(s.start + 0.2, +val));
                if (key === "title" || key === "intent")
                    s[key] = String(val);
                else
                    s[key] = +val;
                refresh();
            };
            label.append(input);
            form.append(label);
        }
        $("words").replaceChildren();
        for (let w of (current().take ? p.takes[current().take].words ?? [] : p.words))
            if (w.start >= current().start && w.start < current().end)
                button($("words"), w.text, () => seek(w.start));
        const requests = $("requests");
        requests.replaceChildren();
        for (const n of Object.values(directions ?? p.directions ?? {})) {
            const id = ids().find(k => take(scene(k)) === n.take &&
                scene(k).start <= n.start && scene(k).end > n.start);
            const row = document.createElement("p");
            const label = n.status + " · " + n.take + " · " + fmt(n.start) + " · " + n.text;
            if (id)
                button(row, label, () => focusScene(id, n.start));
            else
                row.textContent = label;
            if (n.resolution)
                row.append(" " + n.resolution);
            requests.append(row);
        }
        $("directions").hidden = !requests.childElementCount;
        $("notes").replaceChildren();
        for (let n of p.notes)
            if (!n.repeat_id && n.version === version.value && Object.hasOwn(p.scenes, n.id) && Number.isFinite(n.at))
                button($("notes"), n.id + " · " + fmt(n.at) + "   " + n.text, () => focusScene(n.id, n.sceneTime === undefined ? n.at : scene(n.id).start + n.sceneTime));
    }
    function play(list, join = false) {
        if (!v.paused) {
            seek(v.currentTime);
            return;
        }
        queue = list.map(sceneId => ({ ...scene(sceneId), sceneId }));
        if (join) {
            if (queue.length !== 2)
                return;
            queue[0].start = Math.max(queue[0].start, queue[0].end - 1.25);
            queue[1].end = Math.min(queue[1].end, queue[1].start + 1.25);
        }
        next();
    }
    function next() {
        let item = queue.shift();
        if (!item) {
            v.pause();
            return;
        }
        selected = item.sceneId;
        switchTake(item);
        refresh();
        stop = item.end;
        v.currentTime = item.start;
        v.play();
    }
    v.onended = () => { if (queue.length)
        next(); };
    $("play").onclick = () => play(kept());
    $("here").onclick = () => {
        const at = v.currentTime, list = kept(), index = list.indexOf(selected);
        if (index < 0)
            return;
        const resume = v.paused && at >= current().start && at < current().end;
        play(list.slice(index));
        if (resume)
            v.currentTime = at;
    };
    noteInput.onfocus = () => v.pause();
    $("raw").onclick = () => {
        queue = [];
        stop = duration;
        v.paused ? v.play() : v.pause();
    };
    $("join").onclick = () => {
        let list = kept(), i = list.indexOf(selected);
        if (i >= 0)
            play(list.slice(i, i + 2), true);
    };
    $("split").onclick = () => {
        let s = current(), t = v.currentTime;
        if (t - s.start < 0.2 || s.end - t < 0.2)
            return;
        snapshot();
        let key = selected + "_2";
        while (scene(key))
            key += "_2";
        p.scenes[key] = { ...s, start: t };
        s.end = t;
        for (let order of Object.values(p.versions))
            if (order.includes(selected))
                order.splice(order.indexOf(selected) + 1, 0, key);
        for (let n of p.notes)
            if (!n.repeat_id && !("sha256" in n) && n.id === selected && n.sceneTime === undefined && n.at >= t)
                n.id = key;
        focusScene(key);
    };
    $("noteform").onsubmit = (e) => {
        e.preventDefault();
        if (!noteInput.value.trim())
            return;
        snapshot();
        let at = v.currentTime, id = [selected, ...ids()].find((k) => take(scene(k)) === active && scene(k).start <= at && scene(k).end > at) ||
            selected;
        p.notes.push({ version: version.value, id, at, text: noteInput.value });
        noteInput.value = "";
        refresh();
    };
    $("save").onclick = () => {
        let a = document.createElement("a");
        a.href = URL.createObjectURL(new Blob([payload()], { type: "application/json" }));
        a.download = "cutlet-draft.json";
        a.click();
        if (!live) {
            saved = draft();
            status.textContent = "Draft exported · Run cutlet apply FILE";
        }
        setTimeout(() => URL.revokeObjectURL(a.href), 2000);
    };
    function x(t) {
        return ((t - left) / span) * wave.width;
    }
    function time(e) {
        return Math.max(0, Math.min(duration, left + (e.offsetX / wave.clientWidth) * span));
    }
    function gesture(e, t) {
        if (e.shiftKey)
            return "range";
        const { start, end } = current();
        // Keep the middle grabbable even when the scene is narrow at this zoom.
        const handle = Math.min(span * 8 / wave.clientWidth, (end - start) / 4);
        if (Math.abs(t - start) <= handle)
            return "start";
        if (Math.abs(t - end) <= handle)
            return "end";
        return t > start && t < end ? "move" : "range";
    }
    wave.onpointerdown = (e) => {
        if (drag || e.button !== 0 || !e.isPrimary)
            return;
        const anchor = time(e), { start, end } = current();
        const mode = gesture(e, anchor);
        drag = { pointer: e.pointerId, anchor, mode, start, end, moved: false };
        wave.setPointerCapture(e.pointerId);
        if (mode === "move")
            wave.style.cursor = "grabbing";
        seek(mode === "start" || mode === "end" ? current()[mode] : anchor);
    };
    // Preview only. A completed gesture becomes one undo step.
    function previewTrim(e) {
        if (!drag || drag.pointer !== e.pointerId)
            return;
        const t = time(e), { anchor, mode } = drag;
        if (!drag.moved && Math.abs(t - anchor) * wave.clientWidth < 3 * span)
            return;
        drag.moved = true;
        if (mode === "move") {
            const { start, end } = current();
            const delta = Math.max(-start, Math.min(duration - end, t - anchor));
            drag.start = start + delta;
            drag.end = end + delta;
        }
        else if (mode === "start")
            drag.start = Math.min(t, drag.end - 0.2);
        else if (mode === "end")
            drag.end = Math.max(t, drag.start + 0.2);
        else {
            drag.start = Math.min(anchor, t);
            drag.end = Math.max(anchor, t);
        }
        v.currentTime = mode === "range" ? t : mode === "end" ? drag.end : drag.start;
        const length = drag.end - drag.start;
        $("scale").textContent = (mode === "range" ? "New segment" : selected) + " · " + fmt(drag.start) + " – " +
            fmt(drag.end) + " · " + (length < 0.19999 ? "Minimum 0.20s" : fmt(length));
    }
    wave.onpointermove = (e) => {
        if (drag)
            return previewTrim(e);
        const mode = gesture(e, time(e));
        wave.style.cursor = mode === "move" ? "grab" : mode === "range" ? "crosshair" : "ew-resize";
    };
    wave.onpointerup = (e) => {
        if (!drag || drag.pointer !== e.pointerId)
            return;
        previewTrim(e);
        const { anchor, mode, moved, start, end } = drag;
        wave.style.cursor = "";
        drag = undefined;
        if (!moved && mode === "range") {
            const id = ids().find(k => take(scene(k)) === active &&
                scene(k).start <= anchor && anchor < scene(k).end);
            if (id)
                selected = id;
        }
        else if (moved && end - start >= 0.19999 && mode === "range") {
            snapshot();
            let index = 1;
            while (Object.hasOwn(p.scenes, "range_" + index))
                index++;
            const id = "range_" + index;
            p.scenes[id] = {
                take: current().take, start, end, keep: true, gain: 0, zoom: 1,
                title: "", intent: "", text: "", reason: "Waveform selection",
            };
            ids().splice(ids().indexOf(selected) + 1, 0, id);
            selected = id;
            seek(start);
        }
        else if (moved && end - start >= 0.19999 &&
            (start !== current().start || end !== current().end)) {
            snapshot();
            Object.assign(current(), { start, end });
            if (mode === "move")
                seek(start);
        }
        refresh();
    };
    wave.onpointercancel = wave.onlostpointercapture = (e) => {
        if (drag?.pointer === e.pointerId) {
            drag = undefined;
            wave.style.cursor = "";
        }
    };
    for (let [key, f] of [
        ["plus", 0.5],
        ["minus", 2],
    ])
        $(key).onclick = () => {
            span = Math.min(duration, Math.max(1, span * f));
            center(v.currentTime);
        };
    function draw() {
        if (!v.paused && !v.seeking && v.currentTime >= stop - 0.012)
            next();
        if (!v.paused && (v.currentTime > left + span || v.currentTime < left))
            center(v.currentTime);
        $("play").textContent = v.paused ? "Play cut" : "Pause";
        $("clock").textContent = fmt(v.currentTime) + " / " + fmt(duration);
        if (!drag)
            $("scale").textContent = fmt(left) + " – " + fmt(left + span);
        let W = (wave.width = wave.clientWidth), H = (wave.height = 126);
        ctx.fillStyle = "#1c2428";
        ctx.fillRect(0, 0, W, H);
        for (let id of ids()) {
            let s = scene(id);
            if (take(s) !== active)
                continue;
            ctx.fillStyle = s.keep ? "#1b4547" : "#523439";
            ctx.fillRect(x(s.start), 0, x(s.end) - x(s.start) - 1, H);
            ctx.fillStyle = "#d3dfe2";
            ctx.fillText(id, x(s.start) + 6, 16);
        }
        ctx.fillStyle = "#6fcdc1";
        for (let i = 0; i < W; i += 2) {
            let a = Math.floor(((left + (span * i) / W) / duration) * peaks.length), b = Math.ceil(((left + (span * (i + 2)) / W) / duration) * peaks.length), peak = 0;
            for (let j = a; j < b; j++)
                peak = Math.max(peak, peaks[j] || 0);
            let h = 1 + 48 * Math.sqrt(peak);
            ctx.fillRect(i, 68 - h, 1, h * 2);
        }
        const bounds = drag ?? current();
        if (drag?.moved) {
            ctx.fillStyle = "#05060799";
            ctx.fillRect(0, 0, x(bounds.start), H);
            ctx.fillRect(x(bounds.end), 0, W - x(bounds.end), H);
        }
        ctx.fillStyle = drag?.moved ? "#bcf58b40" : "#bcf58b20";
        ctx.fillRect(x(bounds.start), 0, x(bounds.end) - x(bounds.start), H);
        ctx.fillStyle = bounds.end - bounds.start < 0.19999 ? "#ff8878" : "#bcf58b";
        for (let t of [bounds.start, bounds.end])
            ctx.fillRect(x(t) - 2, 0, 4, H);
        ctx.fillStyle = "white";
        ctx.fillRect(x(v.currentTime), 0, 2, H);
        requestAnimationFrame(draw);
    }
    document.onkeydown = (e) => {
        if (drag) {
            if (e.code === "Escape") {
                wave.releasePointerCapture(drag.pointer);
                wave.style.cursor = "";
                drag = undefined;
            }
            return;
        }
        if (live && (e.ctrlKey || e.metaKey) && e.code === "KeyS") {
            e.preventDefault();
            if (document.activeElement instanceof HTMLInputElement)
                document.activeElement.blur();
            commit.click();
        }
        if (e.code === "Space" && e.target === document.body) {
            e.preventDefault();
            $("play").click();
        }
    };
    focusScene(selected);
    draw();
})();
