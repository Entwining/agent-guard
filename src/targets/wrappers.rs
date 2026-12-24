use super::*;

pub(super) fn child(command: &CommandRecord, argv: &[Word], cwd: &str) -> CommandRecord {
    CommandRecord {
        function: false,
        argv: argv.to_vec(),
        redirects: Vec::new(),
        pipeline: command.pipeline,
        cwd: cwd.to_owned(),
        shell_cwd: cwd.to_owned(),
        nested: command.nested,
        in_tool_shell: command.in_tool_shell,
        shown: command.shown,
        respelled: command.respelled || command.handoff.is_some(),
        program: (!argv.is_empty()).then_some(0),
        wrappers: command.wrappers.clone(),
        wrapper_files: Vec::new(),
        unproven: None,
        shell: command.shell,
        flags: command.flags.clone(),
        items: command.items.clone(),
        handoff: None,
        stdin: command.stdin.clone(),
    }
}

pub(super) fn infer_forwarded(
    argv: &[Word],
    command: &CommandRecord,
    cwd: &str,
    inputs: Inputs<'_>,
    effects: &mut Effects,
    depth: usize,
) {
    let result = infer_at(
        &child(command, argv, cwd),
        cwd,
        inputs.host,
        depth + 1,
        inputs.rules,
    );
    #[cfg(test)]
    {
        effects.owner_visits += result.owner_visits;
        effects.argv_words += result.argv_words;
    }
    merge_effects(effects, result);
}

pub(super) fn at(path: &str, base: &str) -> String {
    if path.starts_with('/') || path.starts_with('~') {
        path.to_owned()
    } else {
        format!("{base}/{path}")
    }
}

fn merge_effects(effects: &mut Effects, result: Effects) {
    effects.targets.extend(result.targets);
    effects.gaps.extend(result.gaps);
    effects.code.extend(result.code);
    effects.inline |= result.inline;
    effects.dump |= result.dump;
    effects.process_environment |= result.process_environment;
    effects.bare_stash_restore |= result.bare_stash_restore;
    effects.git_write |= result.git_write;
    if effects.session_kill_by_block_id.is_none() {
        effects.session_kill_by_block_id = result.session_kill_by_block_id;
    }
    effects.workflow = effects.workflow.take().or(result.workflow);
    effects.variable |= result.variable;
    effects.token |= result.token;
    effects.keychain |= result.keychain;
    effects.stored_secret |= result.stored_secret;
    effects.trace |= result.trace;
    effects.replace_advice |= result.replace_advice;
    effects.include_advice |= result.include_advice;
    effects.bre_advice |= result.bre_advice;
}
