use super::*;

#[tokio::test]
async fn active_tools_follow_parallel_calls_and_clear_on_interrupt_or_switch() {
    let dirs = Dirs::new("active-tools");
    dirs.write(
        &dirs.agent().join("ext/statusline.json"),
        json!({"segments":["model","activeTools"]}),
    );
    let mut host = TestHost::start(extension(PathBuf::from("/nonexistent-home")));
    host.initialize_in(dirs.cwd().to_str().unwrap(), dirs.agent().to_str().unwrap())
        .await;
    let mut seen = Seen::default();
    let start = "tool_execution_start";
    let end = "tool_execution_end";
    for (index,(session,name,event,expected)) in [
        ("a","session_start",json!({}),"gpt-5"),
        ("a",start,json!({"toolCallId":"1","toolName":"\u{1b}[31mread\u{1b}[0m","args":{"path":"private"}}),"gpt-5 • read"),
        ("a",start,json!({"toolCallId":"0","toolName":"bash","args":{"command":"private"}}),"gpt-5 • read +1"),
        ("a",start,json!({"toolCallId":"1","toolName":"read"}),"gpt-5 • read +1"),
        ("a",end,json!({"toolCallId":"1","result":"private"}),"gpt-5 • bash"),
        ("a","agent_end",json!({"aborted":true}),"gpt-5"),
        ("a",start,json!({"toolCallId":"3","toolName":"edit"}),"gpt-5 • edit"),
        ("b","session_start",json!({}),"gpt-5"),
    ].into_iter().enumerate(){
        let mut snapshot=ctx(&dirs.cwd(),false);
        snapshot["sessionId"]=json!(session);
        let id=index as u64+1;
        seen.responded=false;
        host.request(id,"event",json!({"ctx":snapshot,"name":name,"event":event})).await;
        pump(&mut host,&mut seen,id,|s| s.responded).await;
        assert_eq!(strip(&seen.footers.last().unwrap()[0]),expected);
    }
    host.finish().await.unwrap();
}
