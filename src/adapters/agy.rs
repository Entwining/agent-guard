use super::{CanonicalEvent, Operation, Protocol, absolute_cwd, field, malformed};
use crate::CheckError;
use serde_json::Value;

// The hook can run outside the project, so its working directory is no fallback.
pub(super) fn decode(value: &Value, protocol: Protocol) -> Result<CanonicalEvent, CheckError> {
    let call = &value["toolCall"];
    let tool = field(call, "name")?;
    let input = &call["args"];
    let mut cwd = value.get("cwd");
    let operation = match tool.as_str() {
        "run_command" => {
            cwd = input.get("Cwd").or(cwd);
            Operation::Shell(field(input, "CommandLine")?)
        }
        "read_file" => Operation::Read(field(input, "Path")?),
        "write_file" | "edit_file" => Operation::Write(field(input, "Path")?),
        _ => return Err(malformed()),
    };
    let cwd = cwd.map_or(Some(""), Value::as_str).ok_or_else(malformed)?;
    Ok(CanonicalEvent {
        operation,
        cwd: absolute_cwd(cwd, protocol)?,
        tool,
        input: input.clone(),
    })
}
