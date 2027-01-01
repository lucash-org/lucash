//! Preflight limits for logical embedded script occurrences and bytes.

use super::{classify::TargetKind, parse::Node};
use crate::Diagnostic;

const MAX_SCRIPTS: usize = 512;
const MAX_EXTRACTED_BYTES: usize = 16 * 1024 * 1024;

/// Count logical run occurrences (including aliases) before building line maps,
/// scrubbing expressions or analyzing privileged triggers. An over-budget file
/// is rejected as a whole without spending its budget on partial work.
pub(super) fn budget_error(file: &str, root: &Node, target: TargetKind) -> Option<Diagnostic> {
    let groups: Vec<_> = match target {
        TargetKind::Workflow => root
            .get("jobs")
            .and_then(Node::as_map)
            .into_iter()
            .flatten()
            .filter(|(_, job)| job.get("uses").is_none())
            .filter_map(|(_, job)| job.get("steps").and_then(Node::as_seq))
            .collect(),
        TargetKind::CompositeAction => root
            .get("runs")
            .and_then(|runs| runs.get("steps"))
            .and_then(Node::as_seq)
            .into_iter()
            .collect(),
        TargetKind::NonCompositeAction | TargetKind::Unrecognized => return None,
    };
    let mut bytes = 0usize;
    let runs = groups
        .into_iter()
        .flatten()
        .filter_map(|step| step.get("run"))
        .filter_map(|node| node.as_str().map(|script| (node, script.len())));
    for (index, (node, len)) in runs.enumerate() {
        bytes = bytes.saturating_add(len);
        let message = if index >= MAX_SCRIPTS {
            "YAML file exceeds maximum of 512 embedded scripts"
        } else if bytes > MAX_EXTRACTED_BYTES {
            "embedded YAML scripts exceed 16 MiB"
        } else {
            continue;
        };
        return Some(Diagnostic::at(
            file,
            node.line(),
            node.column(),
            message.to_owned(),
        ));
    }
    None
}
