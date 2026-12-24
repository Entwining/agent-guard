use crate::{CheckError, Coverage, Evaluation, Outcome, adapters::Consumer};
use std::{collections::BTreeSet, fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt};

#[derive(Default, serde::Serialize)]
pub(super) struct Decision {
    pub runtime: Option<Consumer>,
    decision: &'static str,
    reason: Option<&'static str>,
    gaps: BTreeSet<&'static str>,
    elapsed_us: u128,
}

impl Decision {
    pub fn observe(&mut self, result: &Result<Evaluation, CheckError>) {
        (self.decision, self.reason) = match result {
            Err(error) => ("error", Some(error.kind.id())),
            Ok(evaluation) => {
                match &evaluation.coverage {
                    Coverage::SupportedPreflight => {}
                    Coverage::OutsideObservedToolCoverage { .. } => {
                        self.gaps.insert("outside_observed_tool");
                    }
                    Coverage::LimitedPreflight(gaps) => {
                        self.gaps.extend(gaps.iter().map(crate::CoverageGap::id));
                    }
                }
                match &evaluation.outcome {
                    Outcome::NoObjection | Outcome::CoverageInsufficient { .. } => ("allow", None),
                    Outcome::SoftAdvice(_) => ("advice", None),
                    Outcome::ProtectedDenial { reason, .. } => ("deny", Some(reason.rule.id())),
                    Outcome::Refused(cause) => ("refuse", Some(cause.id())),
                }
            }
        };
    }

    pub fn publish(mut self, status: i32, started: std::time::Instant) {
        if status == 1 || self.decision.is_empty() {
            self.decision = "error";
            self.reason = Some(if status == 1 {
                "checker_incomplete"
            } else {
                "usage"
            });
            self.gaps.clear();
        }
        self.elapsed_us = started.elapsed().as_micros();
        // Only an explicit registration supplies the append descriptor. Never
        // send records down a hook pipe or wait on a reader.
        if let Ok(mut file) = OpenOptions::new()
            .append(true)
            .custom_flags(nix::libc::O_NONBLOCK)
            .open("/dev/fd/3")
            && file.metadata().is_ok_and(|m| m.is_file())
            && let Ok(mut line) = serde_json::to_vec(&self)
        {
            line.push(b'\n');
            let _ = file.write(&line);
        }
    }
}
