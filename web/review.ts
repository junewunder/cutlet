(() => {
  interface Beat {
    id: string;
    at: number;
    duration: number;
  }
  interface Version {
    frames: number;
    lufs: string;
    true_peak: string;
    errors: string[];
    info?: string[];
    warnings?: string[];
    timeline: Beat[];
    joins: { at: number; offset: number; pair: string }[];
    sha256: string;
  }
  interface Report {
    cut?: string;
    versions: Record<string, Version>;
    scenes: Record<string, { intent: string }>;
    requests?: {
      take: string;
      start: number;
      text: string;
      heard: Record<string, number>;
    }[];
  }
  const data = JSON.parse(
    document.getElementById("data")!.textContent!,
  );
  const live = !!data.screening, report: Report = data.screening ?? data;
  const $ = <T extends Element = HTMLElement>(s: string) =>
    document.querySelector<T>(s)!;
  const video = $<HTMLVideoElement>("video"),
    select = $<HTMLSelectElement>("select"),
    notes: {
      cut?: string;
      version: string;
      sha256: string;
      id: string;
      at: number;
      sceneTime: number;
      text: string;
    }[] = [];
  const pending: typeof notes = [];
  let saving = false, exported = 0;
  const status = $("output");
  function showNotes() {
    $("#notes").replaceChildren();
    for (const n of [...(data.saved ?? []), ...notes]) {
      const b = document.createElement("button");
      b.textContent = (pending.includes(n) ? "Unsaved · " : "") + n.version + " / " + n.id + " · " + n.at.toFixed(2) + "s   " + n.text;
      b.onclick = () => {
        if (select.value !== n.version) { select.value = n.version; load(); }
        jump(n.at);
      };
      $("#notes").append(b);
    }
  }
  async function save() {
    if (saving || !pending.length) return;
    saving = true;
    $("#retry").hidden = true;
    status.textContent = "Saving…";
    const count = pending.length;
    try {
      const res = await fetch("notes", {method:"POST", headers:{"Content-Type":"application/json"},
        body:JSON.stringify({notes:pending,report:data.report})});
      if (!res.ok) throw Error(await res.text());
      data.revision = (await res.json()).revision;
      pending.splice(0,count);
      saving = false;
      status.textContent = "Notes saved locally · edit.json";
      showNotes();
      if (pending.length) void save();
    } catch (e) {
      status.textContent = "Save unconfirmed · " + e;
      saving = false;
      $("#retry").hidden = false;
    }
  }
  if (live) {
    ($("#editor") as HTMLAnchorElement).href = "./";
    $("#reload").hidden = false;
    $("#reload").onclick = () => location.reload();
    $("#retry").onclick = save;
    status.textContent = "Screening notes save to edit.json";
    setInterval(async () => {
      try {
        const state = await (await fetch("state")).json();
        if (!saving && !pending.length && (state.report !== data.file || state.revision !== data.revision))
          status.textContent = "Edit or screening updated · Reload latest";
      } catch { status.textContent = "Server unavailable · Export any unsaved notes"; }
    },4000);
  }
  window.onbeforeunload = e => {
    if (saving || (live ? pending.length : notes.length !== exported) || $("input").matches(":valid")) {
      e.preventDefault(); e.returnValue = true;
    }
  };
  video.onerror = () => { status.textContent = "Master unavailable · Check the render and reload"; };
  let end = Infinity;
  for (let k in report.versions) select.add(new Option(k, k));
  const current = () => report.versions[select.value];
  function jump(at: number, until = Infinity) {
    end = until;
    video.currentTime = at;
    video.play();
  }
  video.ontimeupdate = () => {
    if (video.currentTime >= end) {
      video.pause();
      end = Infinity;
    }
  };
  function row(label: string, action: () => void) {
    let b = document.createElement("button");
    b.textContent = label;
    b.onclick = action;
    $("aside").append(b);
  }
  function load() {
    let v = current();
    end = Infinity;
    video.src = select.value + ".mp4" + (live ? "?" + v.sha256 : "");
    const info = v.info ?? v.warnings ?? [];
    $("#qc").textContent = [
      v.frames +
        " frames · " +
        v.lufs +
        " LUFS · " +
        v.true_peak +
        " dBTP · " +
        v.errors.length +
        " errors · " +
        info.length +
        " measurements",
      ...v.errors,
      ...info,
    ].join("\n");
    const open = report.requests ?? [];
    $("#requests").hidden = !open.length;
    $("#requests div").replaceChildren(
      ...open.map((r) => {
        const at = r.heard[select.value],
          line = document.createElement(at === undefined ? "p" : "button");
        line.textContent =
          (at === undefined
            ? "Not in this version"
            : "Heard at " + at.toFixed(2) + "s") +
          " · " + r.take + " " + r.start.toFixed(2) + "s   " + r.text;
        if (at !== undefined) line.onclick = () => jump(at);
        return line;
      }),
    );
    $("aside").replaceChildren();
    v.timeline.forEach((s, i) => {
      row(
        s.at.toFixed(2) +
          "s   /   " +
          s.id +
          "   " +
          report.scenes[s.id].intent,
        () => jump(s.at),
      );
      let j = v.joins[i];
      if (j)
        row(
          "↳  Play join   " + j.pair + "   /   " + j.at.toFixed(2) + "s",
          () =>
            jump(
              j.at - j.offset,
              j.at + Math.min(1.25, v.timeline[i + 1].duration),
            ),
        );
    });
  }
  $<HTMLInputElement>("input").onfocus = () => video.pause();
  $("form").onsubmit = (e) => {
    e.preventDefault();
    if (!$<HTMLInputElement>("input").value.trim()) return;
    let at = video.currentTime,
      s = current()
        .timeline.filter((s) => s.at <= at)
        .pop()!;
    notes.push({
      cut: report.cut,
      version: select.value,
      sha256: current().sha256,
      id: s.id,
      at,
      sceneTime: at - s.at,
      text: $<HTMLInputElement>("input").value,
    });
    if (live) {
      pending.push(notes[notes.length-1]);
      void save();
    }
    showNotes();
    $<HTMLInputElement>("input").value = "";
  };
  $("#save").onclick = () => {
    let a = document.createElement("a");
    a.href = URL.createObjectURL(new Blob([JSON.stringify(notes, null, 2)]));
    a.download = "notes.json";
    a.click();
    exported = notes.length;
    setTimeout(() => URL.revokeObjectURL(a.href),2000);
  };
  select.onchange = () => {
    const at = video.currentTime, playing = !video.paused;
    load();
    video.currentTime = at;
    if (playing) void video.play();
  };
  showNotes();
  load();
})();
