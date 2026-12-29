use crate::{media::*, project::*};
use anyhow::{Result, ensure};
use fontdue::Font;
use std::{
    fs,
    path::{Path, PathBuf},
};

fn card(path: &Path, font: &Font, [w, h]: [u32; 2], text: &str, caption: bool) -> Result<()> {
    let mut px = w.min(h) as f32 * 0.085;
    let width = loop {
        let width = text
            .chars()
            .map(|c| font.metrics(c, px).advance_width)
            .sum::<f32>();
        if width < w as f32 * 0.84 {
            break width.ceil() as usize;
        }
        px -= 1.;
        ensure!(px >= 11., "text too wide: {text}")
    };
    let (width, height) = (width + 32, (px * 1.4) as usize + 10);
    let mut data = vec![0; 4 * width * height];
    let (bg, fg) = if caption {
        ([16, 23, 36, 238], [255, 255, 255])
    } else {
        ([200, 255, 118, 255], [16, 23, 36])
    };
    for (i, p) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = i % width;
        let y = i / width;
        if (x.abs_diff(x.clamp(9, width - 10))).pow(2)
            + (y.abs_diff(y.clamp(9, height - 10))).pow(2)
            <= 81
        {
            p.copy_from_slice(&bg)
        }
    }
    let mut pen = 16f32;
    for c in text.chars() {
        let (m, bitmap) = font.rasterize(c, px);
        let left = pen.round() as i32 + m.xmin;
        let top = (height as f32 * 0.5 + px * 0.32) as i32 - m.ymin - m.height as i32;
        for (i, a) in bitmap.iter().enumerate() {
            let x = left + (i % m.width) as i32;
            let y = top + (i / m.width) as i32;
            if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
                continue;
            }
            let offset = (y as usize * width + x as usize) * 4;
            for j in 0..3 {
                data[offset + j] =
                    ((bg[j] as u32 * (255 - *a as u32) + fg[j] as u32 * (*a as u32)) / 255) as u8
            }
        }
        pen += m.advance_width;
    }
    let mut encoder = png::Encoder::new(fs::File::create(path)?, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&data)?;
    Ok(())
}

pub fn layer_geometry(l: &Layer, w: u32, color: &str) -> String {
    let mut chain = vec!["fps=30".to_string(), format!("{color}format=rgba")];
    if let Some([x, y, cw, ch]) = l.crop {
        chain.push(format!("crop=iw*{cw}:ih*{ch}:iw*{x}:ih*{y}"))
    }
    if l.flip {
        chain.push("hflip".into())
    }
    let width = (l.width * w as f64).round() as u32;
    chain.push(format!("scale={width}:-1"));
    chain.join(",")
}

pub fn scene(
    p: &Project,
    s: &Scene,
    font: &Font,
    colors: &crate::color::Plan,
    dest: &Path,
) -> Result<()> {
    let mut cmd = ff();
    let tmp = tempfile::tempdir()?;
    let [w, h] = p.size;
    let frames = s.frames();
    let duration = frames as f64 / 30.;
    let (source, track, _) = p.recording(s);
    let len = (s.end - s.start).to_string();
    cmd.args(["-ss", &s.start.to_string(), "-t", &len, "-i"])
        .arg(source);
    let mut index = 0;
    let speed = s.broll.as_ref().and_then(|b| b.speed).unwrap_or(1.);
    if let Some(b) = &s.broll {
        let len = ((s.end - s.start) * speed).to_string();
        cmd.args(["-ss", &b.start.to_string(), "-t", &len, "-i"])
            .arg(&b.path);
        index += 1;
    }
    let timing = if speed == 1. {
        String::new()
    } else {
        format!("settb=AVTB,setpts=(PTS-STARTPTS)/{speed},")
    };
    // Scene time after retiming, original picture coordinates before framing.
    let mut covers = String::new();
    for c in &s.redact {
        let [x, y, width, height] = c.region;
        covers.push_str(&format!("drawbox=x=floor(iw*{x}):y=floor(ih*{y}):w=ceil(iw*{width})+1:h=ceil(ih*{height})+1:color=black:t=fill:enable='gte(t,{})*lt(t,{})',",c.at,c.until));
    }
    let picture = s.broll.as_ref().map_or(source, |b| b.path.as_path());
    let color = &colors.picture[picture];
    let framing = s.framing(p.size);
    let mut filters = vec![format!(
        "[{index}:v]{timing}fps=30,tpad=stop_mode=clone:stop_duration=0.5,trim=end_frame={frames},setpts=PTS-STARTPTS,{color}{covers}{framing},setsar=1[v{index}]"
    )];
    if let Some(art) = &s.art {
        cmd.arg("-i").arg(art);
        index += 1;
        filters.push(format!(
            "[{index}:v]{}format=rgba,scale={w}:{h}[art];[v{}][art]overlay[v{index}]",
            colors.layer[art],
            index - 1
        ));
    }
    for layer in &s.layers {
        index += 1;
        cmd.args([
            "-ss",
            &layer.start.to_string(),
            "-t",
            &layer.duration.to_string(),
            "-i",
        ])
        .arg(&layer.path);
        let layer_color = &colors.layer[&layer.path];
        let mut chain = layer_geometry(layer, w, layer_color);
        if let Some(outline) = &layer.outline {
            // Dilate the resized alpha and put a solid colour behind the
            // original. Even padding preserves the 4:2:0 overlay origin.
            let [r, g, b] = outline.rgb()?;
            let pad = outline.width.next_multiple_of(2);
            let dilate = (0..outline.width)
                .map(|i| {
                    if i % 2 == 0 {
                        ",dilation"
                    } else {
                        ",dilation=coordinates=90"
                    }
                })
                .collect::<String>();
            chain.push_str(&format!(
                ",format=rgba,pad=iw+{pad}*2:ih+{pad}*2:{pad}:{pad}:color=black@0,split=3[fg{index}][paint{index}][mask{index}];\
                [mask{index}]alphaextract{dilate}[wide{index}];\
                [paint{index}]lutrgb=r={r}:g={g}:b={b}[ink{index}];\
                [ink{index}][wide{index}]alphamerge[border{index}];\
                [border{index}][fg{index}]overlay=format=rgb:alpha=straight"
            ));
        }
        filters.push(format!("[{index}:v]{chain},setpts=PTS-STARTPTS+{}/TB[layer{index}];[v{}][layer{index}]overlay=x='W*{}-w/2':y='H*{}-h/2':eof_action=pass:repeatlast=0:enable='gte(t,{})*lt(t,{})'[v{index}]",layer.at,index-1,layer.x,layer.y,layer.at,layer.at+layer.duration));
    }
    if let Some(slide) = &s.slide {
        index += 1;
        cmd.arg("-i").arg(&slide.path);
        let width = (slide.width * w as f64).round() as u32;
        let progress = format!("(t-{})/{}", slide.at, slide.duration);
        let x = match slide.direction {
            Direction::Right => format!("-w+(W+w)*{progress}"),
            Direction::Left => format!("W-(W+w)*{progress}"),
        };
        filters.push(format!("[{index}:v]{}format=rgba,scale={width}:-1[slide];[v{}][slide]overlay=x='{x}':y='(H-h)*{}':eval=frame:enable='between(t,{},{})'[v{index}]",colors.layer[&slide.path],index-1,slide.y,slide.at,slide.at+slide.duration));
    }
    let mut cards = p
        .cues(s)
        .into_iter()
        .map(|(a, b, t)| (a, b, t, true))
        .collect::<Vec<_>>();
    if !s.title.is_empty() {
        cards.push((0., duration, s.title.clone(), false))
    }
    for (a, b, t, caption) in cards {
        index += 1;
        let path = tmp.path().join(format!("{index}.png"));
        card(&path, font, p.size, &t, caption)?;
        cmd.arg("-i").arg(path);
        filters.push(format!(
            "[v{}][{index}:v]overlay=x=(W-w)/2:y=H*{}-h/2:enable='gte(t,{a})*lt(t,{b})'[v{index}]",
            index - 1,
            if caption { 0.79 } else { 0.15 }
        ));
    }
    filters.push(format!("[{}]aresample=48000,volume={}dB,apad,atrim=end_sample={},afade=in:d=0.008,afade=out:st={}:d=0.008[voice]",audio_map(track)?,s.gain,frames*1600,duration-0.008));
    let audio = if let Some(e) = &s.sfx {
        cmd.arg("-i").arg(&e.path);
        filters.push(format!("[{}:a]volume={}dB,adelay={}:all=1[cue];[voice][cue]amix=duration=first:normalize=0[mix]",index+1,e.gain,(1000.*e.at).round()));
        "[mix]"
    } else {
        "[voice]"
    };
    // The inputs already match. This holds the output there whatever format the
    // overlays agreed on between themselves.
    filters.push(format!(
        "[v{index}]scale=out_color_matrix=bt709:out_range=tv,format={},{}[v{}]",
        crate::color::PIXELS,
        crate::color::SET,
        index + 1
    ));
    index += 1;
    cmd.args(crate::color::TAGS);
    run(cmd
        .args([
            "-filter_complex",
            &filters.join(";"),
            "-map",
            &format!("[v{index}]"),
            "-map",
            audio,
            "-ac",
            "2",
            "-c:a",
            "pcm_f32le",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "17",
            "-pix_fmt",
            crate::color::PIXELS,
        ])
        .arg(dest))?;
    Ok(())
}

pub fn assemble(
    clips: &[PathBuf],
    bed: Option<&Asset>,
    target: Sound,
    frames: usize,
    dest: &Path,
) -> Result<()> {
    let list = dest.with_extension("txt");
    fs::write(
        &list,
        clips
            .iter()
            .map(|c| format!("file '{}'\n", c.to_string_lossy().replace('\'', "'\\''")))
            .collect::<String>(),
    )?;
    // Keep the unbounded mix in float until the program gain and limiter.
    let mix = dest.with_extension("wav");
    let mut cmd = ff();
    cmd.args(["-f", "concat", "-safe", "0", "-i"]).arg(&list);
    if let Some(b) = bed {
        cmd.args(["-stream_loop","-1","-t",&(frames as f64/30.).to_string(),"-i"]).arg(&b.path)
            .args(["-filter_complex",&format!(
                "[0:a]asplit[voice][key];[1:a]aresample=48000,volume={}dB[bed];[bed][key]sidechaincompress=threshold=0.02:ratio=4:attack=35:release=750:detection=rms[duck];[voice][duck]amix=duration=first:normalize=0[m]",b.gain),"-map","[m]"]);
    }
    run(cmd
        .args(["-vn", "-c:a", "pcm_f32le", "-rf64", "auto"])
        .arg(&mix))?;
    let measure = |file: &Path| -> Result<(f64, f64)> {
        let meter = crate::qc::loudness(file)?;
        Ok((
            meter["input_i"].as_str().unwrap_or("-inf").parse()?,
            meter["input_tp"].as_str().unwrap_or("-inf").parse()?,
        ))
    };
    let (level, _) = measure(&mix)?;
    let mut gain = if level.is_finite() {
        target.lufs - level
    } else {
        0.
    };
    let mut ceiling = target.true_peak - 0.7;
    // AAC can overshoot. Always retry from PCM, never cascade lossy encodes.
    for _ in 0..4 {
        let limit = 10f64.powf(ceiling / 20.).max(0.0625);
        run(ff().args(["-f","concat","-safe","0","-i"]).arg(&list)
            .arg("-i").arg(&mix).args(["-map","0:v","-map","1:a","-af",
            &format!("volume={gain}dB,aresample=192000,alimiter=limit={limit}:level=0:latency=1:release=100,aresample=48000"),
            "-c:v","copy","-c:a","aac","-b:a","192k","-movflags","+faststart"]).arg(dest))?;
        let (actual, peak) = measure(dest)?;
        if peak > target.true_peak {
            ceiling -= peak - target.true_peak + 0.4;
        } else if !actual.is_finite() || (actual - target.lufs).abs() < 0.5 {
            break;
        }
        if actual.is_finite() {
            gain += (target.lufs - actual).clamp(-3., 3.);
        }
    }
    Ok(())
}
