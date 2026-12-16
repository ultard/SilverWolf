use protocol::is_obfuscated_name;

const REQUEST_SUFFIX: &str = "CsReq";
const COMMAND_SUFFIXES: [&str; 3] = [REQUEST_SUFFIX, "ScRsp", "Notify"];
const HANDLER_PREFIXES: [&str; 2] = ["On", "Cmd"];
const VERB_PREFIXES: [&str; 2] = ["Send", "Handle"];

pub fn in_function_name(function: &str) -> Option<&str> {
    let method = function.rsplit('.').next().unwrap_or(function);
    let word = method
        .split(|character: char| !character.is_ascii_alphanumeric())
        .find(|word| !word.is_empty())?;

    command_name(without_prefixes(word))
}

pub fn in_text(text: &str) -> impl Iterator<Item = &str> {
    text.split(|character: char| !character.is_ascii_alphanumeric())
        .filter_map(|word| command_name(without_handler_prefixes(word)))
}

pub fn is_request(name: &str) -> bool {
    name.ends_with(REQUEST_SUFFIX)
}

pub fn has_command_suffix(name: &str) -> bool {
    COMMAND_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
}

fn command_name(word: &str) -> Option<&str> {
    let suffix = COMMAND_SUFFIXES.into_iter().find(|suffix| word.ends_with(suffix))?;
    let subject = &word[..word.len() - suffix.len()];
    let is_command = subject.starts_with(|character: char| character.is_ascii_uppercase()) && !is_obfuscated_name(word);

    is_command.then_some(word)
}

fn without_prefixes(word: &str) -> &str {
    let rest = without_handler_prefixes(word);

    if rest.len() < word.len() {
        return rest;
    }

    stripped_prefix(rest, &VERB_PREFIXES).unwrap_or(rest)
}

fn without_handler_prefixes(word: &str) -> &str {
    let mut rest = word;

    while let Some(stripped) = stripped_prefix(rest, &HANDLER_PREFIXES) {
        rest = stripped;
    }

    rest
}

fn stripped_prefix<'a>(word: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    prefixes.iter().find_map(|prefix| {
        word.strip_prefix(prefix)
            .filter(|rest| rest.starts_with(|character: char| character.is_ascii_uppercase()))
    })
}

#[cfg(test)]
mod tests {
    use super::{has_command_suffix, in_function_name, in_text, is_request};

    #[test]
    fn handlers_and_senders_name_their_command() {
        assert_eq!(
            in_function_name("RPG.Client.PlayerModule._CmdPlayerGetTokenScRsp"),
            Some("PlayerGetTokenScRsp")
        );
        assert_eq!(
            in_function_name("RPG.Client.TrialModule.OnCmdEnterTrialActivityStageScRsp"),
            Some("EnterTrialActivityStageScRsp")
        );
        assert_eq!(
            in_function_name("RPG.Client.RelicModule.SendAddRelicFilterPlanCsReq"),
            Some("AddRelicFilterPlanCsReq")
        );
        assert_eq!(
            in_function_name("FriendModule._CmdHandleFriendScRsp"),
            Some("HandleFriendScRsp")
        );
        assert_eq!(
            in_function_name("MailModule.<>c.<OnNewMailScNotify>b__3_0"),
            Some("NewMailScNotify")
        );
        assert_eq!(
            in_function_name("RPG.Client.PlayerModule._HandlePlayerInBlackList"),
            None
        );
        assert_eq!(in_function_name("ABCDEFGHIJK.KJAFBEGOCHP"), None);
    }

    #[test]
    fn log_lines_name_commands_as_whole_words() {
        let names: Vec<&str> = in_text("PlayerGetTokenScRsp.Retcode = {0} in OnGetMailScRsp, SendMsgCsReq").collect();

        assert_eq!(names, ["PlayerGetTokenScRsp", "GetMailScRsp", "SendMsgCsReq"]);
        assert_eq!(in_text("ScRsp failed").count(), 0);
        assert!(is_request("GetMailCsReq"));
        assert!(!is_request("NewMailScNotify"));
        assert!(has_command_suffix("NewMailScNotify"));
        assert!(!has_command_suffix("MailInfo"));
    }
}
