"use strict";
(() => {
    const [p, sources] = JSON.parse(document.getElementById("data").textContent);
    const $ = (id) => document.getElementById(id);
    const v = $("v"), wave = $("wave"), ctx = wave.getContext("2d"), version = $("version");
    const noteInput = $("note");
    const ids = () => p.versions[version.value], scene = (k) => p.scenes[k], kept = () => ids().filter((k) => scene(k).keep);
    for (const name in p.versions)
        version.add(new Option(name, name));
    let active = "original";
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
    function snapshot() {
        historyStack.push(JSON.stringify([p, selected, version.value]));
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
    version.onchange = () => focusScene(kept()[0] || ids()[0]);
    $("undo").onclick = () => {
        if (!historyStack.length)
            return;
        let [old, id, name] = JSON.parse(historyStack.pop());
        Object.assign(p, old);
        version.value = name;
        focusScene(id);
    };
    function refresh() {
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
        for (let w of (current().take ? p.takes[current().take].words : p.words))
            if (w.start >= current().start && w.start < current().end)
                button($("words"), w.text, () => seek(w.start));
        const requests = $("requests");
        requests.replaceChildren();
        for (const n of Object.values(p.directions ?? {})) {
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
            if (!n.repeat_id && n.version === version.value)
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
            if (n.id === selected && n.sceneTime === undefined && n.at >= t)
                n.id = key;
        focusScene(key);
    };
    $("noteform").onsubmit = (e) => {
        e.preventDefault();
        snapshot();
        let at = v.currentTime, id = ids().find((k) => take(scene(k)) === active && scene(k).start <= at && scene(k).end > at) ||
            selected;
        p.notes.push({ version: version.value, id, at, text: noteInput.value });
        noteInput.value = "";
        refresh();
    };
    $("save").onclick = () => {
        let a = document.createElement("a");
        a.href = URL.createObjectURL(new Blob([JSON.stringify(p, null, 2)], { type: "application/json" }));
        a.download = "edit.json";
        a.click();
        setTimeout(() => URL.revokeObjectURL(a.href), 2000);
    };
    function x(t) {
        return ((t - left) / span) * wave.width;
    }
    function time(e) {
        return Math.max(0, Math.min(duration, left + (e.offsetX / wave.clientWidth) * span));
    }
    wave.onpointerdown = (e) => {
        let t = time(e), s = current();
        drag = ["start", "end"].find((k) => Math.abs(t - s[k]) < (span * 12) / wave.clientWidth);
        if (drag) {
            snapshot();
            wave.setPointerCapture(e.pointerId);
            seek(s[drag]);
        }
        else {
            let id = ids().find((k) => take(scene(k)) === active && scene(k).start <= t && scene(k).end > t);
            if (id)
                selected = id;
            seek(t);
            refresh();
        }
    };
    wave.onpointermove = (e) => {
        if (!drag)
            return;
        let t = time(e), s = current();
        s[drag] =
            drag === "start" ? Math.min(t, s.end - 0.2) : Math.max(t, s.start + 0.2);
        v.currentTime = s[drag];
    };
    wave.onlostpointercapture = () => {
        drag = undefined;
        refresh();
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
        ctx.fillStyle = "#bcf58b";
        for (let t of [current().start, current().end])
            ctx.fillRect(x(t) - 2, 0, 4, H);
        ctx.fillStyle = "white";
        ctx.fillRect(x(v.currentTime), 0, 2, H);
        requestAnimationFrame(draw);
    }
    document.onkeydown = (e) => {
        if (e.code === "Space" && e.target === document.body) {
            e.preventDefault();
            $("play").click();
        }
    };
    focusScene(selected);
    draw();
})();
