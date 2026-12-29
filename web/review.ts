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
    versions: Record<string, Version>;
    scenes: Record<string, { intent: string }>;
    requests?: {
      take: string;
      start: number;
      text: string;
      heard: Record<string, number>;
    }[];
  }
  const report: Report = JSON.parse(
    document.getElementById("data")!.textContent!,
  );
  const $ = <T extends Element = HTMLElement>(s: string) =>
    document.querySelector<T>(s)!;
  const video = $<HTMLVideoElement>("video"),
    select = $<HTMLSelectElement>("select"),
    notes: {
      version: string;
      sha256: string;
      id: string;
      at: number;
      sceneTime: number;
      text: string;
    }[] = [];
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
    video.src = select.value + ".mp4";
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
  $("form").onsubmit = (e) => {
    e.preventDefault();
    let at = video.currentTime,
      s = current()
        .timeline.filter((s) => s.at <= at)
        .pop()!;
    notes.push({
      version: select.value,
      sha256: current().sha256,
      id: s.id,
      at,
      sceneTime: at - s.at,
      text: $<HTMLInputElement>("input").value,
    });
    $("pre").textContent = notes
      .map(
        (n) =>
          n.version +
          " / " +
          n.id +
          " +" +
          n.sceneTime.toFixed(2) +
          "s   " +
          n.text,
      )
      .join("\n");
    $<HTMLInputElement>("input").value = "";
  };
  $("#save").onclick = () => {
    let a = document.createElement("a");
    a.href = URL.createObjectURL(new Blob([JSON.stringify(notes, null, 2)]));
    a.download = "notes.json";
    a.click();
  };
  select.onchange = load;
  load();
})();
