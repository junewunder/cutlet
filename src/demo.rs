use crate::media::*;
use anyhow::{Result, ensure};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

pub fn generate() -> Result<()> {
    fs::create_dir_all("media")?;
    let staging = tempfile::tempdir_in("media")?;
    let lines = [
        "How much can you change with a single cut?",
        "Try a different opening.",
        "Keep the rest of your story.",
        "Listen closely at the join.",
    ];
    let mut list = String::new();
    for (i, line) in lines.iter().enumerate() {
        let wav = format!("{i}.wav");
        let clip = format!("{i}.mov");
        run(Command::new("espeak-ng")
            .current_dir(staging.path())
            .args(["-s", "155", "-w", &wav, line]))?;
        let mut child = ff()
            .current_dir(staging.path())
            .args([
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "-video_size",
                "640x360",
                "-framerate",
                "30",
                "-i",
                "-",
                "-i",
                &wav,
                "-af",
                "adelay=250:all=1,apad",
                "-t",
                "4",
                "-ac",
                "2",
                "-ar",
                "48000",
                "-c:v",
                "libx264",
                "-c:a",
                "pcm_s16le",
                "-pix_fmt",
                "yuv420p",
                &clip,
            ])
            .stdin(Stdio::piped())
            .spawn()?;
        let mut pipe = child.stdin.take().unwrap();
        for frame in 0..120 {
            pipe.write_all(&draw(i, frame))?
        }
        drop(pipe);
        ensure!(child.wait()?.success(), "demo encode failed");
        list.push_str(&format!("file '{i}.mov'\n"));
    }
    write(staging.path().join("clips.txt"), list)?;
    run(ff().current_dir(staging.path()).args([
        "-f",
        "concat",
        "-i",
        "clips.txt",
        "-c:v",
        "copy",
        "demo.mp4",
    ]))?;
    fs::rename(staging.path().join("demo.mp4"), "media/demo.mp4")?;
    Ok(())
}
fn draw(i: usize, n: i32) -> Vec<u8> {
    let bg = if i == 1 { [41, 32, 58] } else { [23, 35, 41] };
    let accent = [
        [188, 245, 139],
        [255, 171, 131],
        [99, 218, 214],
        [188, 245, 139],
    ][i];
    let mut data = bg.repeat(640 * 360);
    let mut rect = |x: i32, y: i32, w: i32, h: i32, c: [u8; 3]| {
        for v in y..y + h {
            for u in x..x + w {
                let p = (v * 640 + u) as usize * 3;
                data[p..p + 3].copy_from_slice(&c)
            }
        }
    };
    for y in (0..360).step_by(20) {
        for x in (0..640).step_by(20) {
            rect(x, y, 1, 1, [84, 112, 121])
        }
    }
    for j in 0..3 {
        let x = 94 + 154 * j;
        let y = 122 + (6. * (n as f32 * 0.075 + j as f32).sin()) as i32;
        let on = if i == 2 { j > 0 } else { j == 0 };
        let ink = if on { bg } else { [217, 234, 236] };
        if i != 3 {
            rect(x, y, 144, 110, if on { accent } else { [51, 71, 80] })
        }
        for k in 0..24 {
            let h = 4
                + ((n as f32 * 0.09 + k as f32 * 0.24 + j as f32).sin().abs()
                    * if i == 3 { 48. } else { 22. }) as i32;
            rect(
                x + 12 + k * 5,
                y + 55 - h,
                3,
                h * 2,
                if i == 3 { accent } else { ink },
            );
        }
    }
    rect(76, 265, 488, 2, [81, 100, 108]);
    rect(76, 265, n * 4, 3, accent);
    data
}
