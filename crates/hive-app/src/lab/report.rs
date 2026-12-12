//! Embed only inert JSON. User-supplied model names and YAML never become HTML.
use super::{reading::Metric, study::Study};
use anyhow::Result;
use serde_json::json;

pub fn render(study: &Study) -> Result<String> {
    let metrics: Vec<_> = Metric::ALL.into_iter().map(|m| m.key()).collect();
    let cases = study
        .conditions
        .iter()
        .map(|c| {
            let rows = Metric::ALL
                .into_iter()
                .map(|m| {
                    json!({
                        "stats":c.stats(m),
                        "paired":c.paired(&study.conditions[0],m),
                        "means":c.trials.iter().map(|trial|trial.mean(m)).collect::<Vec<_>>(),
                    })
                })
                .collect::<Vec<_>>();
            json!({"value":c.value,"metrics":rows,"example":c.example,"yaml":c.yaml})
        })
        .collect::<Vec<_>>();
    let data = json!({
        "peakMismatch":study.peak_mismatch(),"version":study.version,"name":study.name,
        "seeds":study.plan.seeds.iter().map(u64::to_string).collect::<Vec<_>>(),
        "steps":study.plan.steps,"discard":study.plan.discard,"samples":study.plan.samples,
        "parameter":study.plan.parameter,"cases":cases,"metrics":metrics,
        "scatterSpecies":study.plan.scatter_species,
    });
    let safe = serde_json::to_string(&data)?
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026");
    Ok(include_str!("report.html").replacen("__HIVE_DATA__", &safe, 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lab::study::{run, Plan};
    #[test]
    fn untrusted_names_cannot_terminate_the_embedded_data_or_inject_markup() {
        let mut cfg =
            hive_core::parse_yaml_config(hive_core::find_preset("21").unwrap().yaml).unwrap();
        cfg.name = "</script><script>malicious()</script> & '晶胞'".into();
        let mut p = Plan::new(&cfg);
        p.steps = 2;
        p.samples = 1;
        p.discard = 0;
        p.order = 5;
        p.seeds = vec![u64::MAX];
        let report = render(&run(&cfg, p, |_, _| true).unwrap()).unwrap();
        assert!(!report.contains("<script>malicious"));
        assert!(report.contains("\\u003c/script\\u003e"));
        assert!(report.contains(&format!("\"{}\"", u64::MAX)));
    }
}
