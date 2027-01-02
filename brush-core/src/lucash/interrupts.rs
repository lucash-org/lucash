//! The end of a line at the prompt when Ctrl+C ends a program of the line.

use crate::{
    ExecutionControlFlow, ExecutionResult, Shell, error, extensions::ShellExtensions,
    traps::TrapSignal,
};

/// Returns the result of a program that a signal ended.
pub(crate) fn ended_by_signal(status: u8) -> ExecutionResult {
    let mut result = ExecutionResult::new(status);
    if status == 130 {
        result.next_control_flow = ExecutionControlFlow::Interrupt;
    }
    result
}

/// Returns whether Ctrl+C ended a program of the result, and makes the flow of
/// the result normal again.
pub(crate) const fn take_interrupt(result: &mut ExecutionResult) -> bool {
    let interrupted = result.is_interrupted();
    if interrupted {
        result.next_control_flow = ExecutionControlFlow::Normal;
    }
    interrupted
}

/// Ends the line after a pipeline with an interrupted program. A script goes
/// on, and so does a shell with a trap for the signal.
pub(crate) fn end_line(shell: &mut Shell<impl ShellExtensions>, result: &mut ExecutionResult) {
    let signal = "INT".parse::<TrapSignal>();
    let trapped = signal
        .as_ref()
        .is_ok_and(|signal| shell.traps().handles(*signal));
    if trapped || !shell.options().interactive {
        return;
    }
    if let Ok(TrapSignal::Signal(native)) = signal {
        let _ = crate::sys::signal::take_caught(native);
    }
    *shell.last_pipeline_statuses_mut() = vec![130];
    *result = ended_by_signal(130);
}

/// Returns the flow that leaves a subshell: only the end of the line does.
pub(crate) fn subshell_flow(
    result: &Result<ExecutionResult, error::Error>,
) -> ExecutionControlFlow {
    match result {
        Ok(result) if result.is_interrupted() => ExecutionControlFlow::Interrupt,
        Err(error) if matches!(error.kind(), error::ErrorKind::Interrupted) => {
            ExecutionControlFlow::Interrupt
        }
        _ => ExecutionControlFlow::Normal,
    }
}
