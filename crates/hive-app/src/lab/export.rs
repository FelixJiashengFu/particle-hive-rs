use super::{reading::Metric, study::Study};
use anyhow::{ensure, Context, Result};
use std::fmt::Write;
use std::{fs, path::Path};

fn field(n: Option<f64>) -> String {
    n.map(|v| v.to_string()).unwrap_or_default()
}

/// Write to a sibling staging directory so a failed export never leaves half a report.
pub fn write_study(study: &Study, out: &Path) -> Result<()> {
    ensure!(!out.exists(), "Output already exists: {}", out.display());
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let tmp = tempfile::tempdir_in(parent)?;
    let dir = tmp.path();
    let mut summary =
        "condition,value,metric,seeds,mean,sem,paired_delta_vs_0,paired_sem\n".to_owned();
    let mut frames = "condition,value,seed,step,time,centers,fitted".to_owned();
    for m in Metric::ALL {
        write!(frames, ",{}", m.key())?;
    }
    frames.push('\n');
    let mut sites =
        "condition,seed,step,id,type,x,y,z,coordination,mean_distance,shift,d2_min,dilation,lost\n"
            .to_owned();
    let mut modes = "condition,seed,step,h,k,l,kx,ky,kz,s_k\n".to_owned();
    for (index, c) in study.conditions.iter().enumerate() {
        fs::write(dir.join(format!("condition-{index:02}.yml")), &c.yaml)?;
        let value = c.value.map(|x| x.to_string()).unwrap_or_default();
        for metric in Metric::ALL {
            let s = c.stats(metric);
            let diff = c.paired(&study.conditions[0], metric);
            writeln!(
                summary,
                "{index},{value},{},{},{},{},{},{}",
                metric.key(),
                c.trials.len(),
                field(s.map(|s| s.mean)),
                field(s.and_then(|s| s.sem)),
                field(diff.map(|s| s.mean)),
                field(diff.and_then(|s| s.sem))
            )?;
        }
        for trial in &c.trials {
            for r in &trial.readings {
                write!(
                    frames,
                    "{index},{value},{},{},{},{},{}",
                    trial.seed, r.step, r.time, r.shell.centers, r.shell.fitted
                )?;
                for m in Metric::ALL {
                    write!(frames, ",{}", field(m.value(r)))?;
                }
                frames.push('\n');
            }
        }
        let map = &c.example.map;
        let seed = c.trials[0].seed;
        let step = map.step;
        for p in &map.sites {
            let [x, y, z] = p.position;
            writeln!(
                sites,
                "{index},{seed},{step},{},{},{x},{y},{z},{},{},{},{},{},{}",
                p.id,
                p.kind,
                field(p.neighbors.as_ref().map(|v| v.len() as f64)),
                field(p.mean_distance),
                field(p.shift),
                field(p.d2_min),
                field(p.dilation),
                field(p.lost.map(|x| x as f64))
            )?;
        }
        if let Some(plane) = &c.example.plane {
            for p in &plane.points {
                let mut idx = [0; 3];
                let mut k = [0.; 3];
                for (i, &a) in plane.axes.iter().enumerate() {
                    idx[a] = p.index[i];
                    k[a] = idx[a] as f64 * plane.spacing[i];
                }
                writeln!(
                    modes,
                    "{index},{seed},{step},{},{},{},{},{},{},{}",
                    idx[0], idx[1], idx[2], k[0], k[1], k[2], p.intensity
                )?;
            }
        }
    }
    for (name, content) in [
        ("summary.csv", summary),
        ("samples.csv", frames),
        ("sites.csv", sites),
        ("modes.csv", modes),
    ] {
        fs::write(dir.join(name), content)?;
    }
    fs::write(dir.join("index.html"), super::report::render(study)?)?;
    fs::write(dir.join("study.json"), serde_json::to_vec(study)?)?;
    ensure!(!out.exists(), "Output path appeared during export");
    fs::rename(dir, out).context("Could not finalize study folder")?;
    Ok(())
}
