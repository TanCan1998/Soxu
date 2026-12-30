const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const args = process.argv.slice(2);
const emit = record => process.stdout.write(`${JSON.stringify(record)}\n`);
assert.equal(path.basename(process.cwd()), 'project-fixture');
assert.equal(args[args.indexOf('--model') + 1], 'group/phase-fixture');
assert(!args.some(arg => arg.startsWith('--model=')));
function assertContext(prompt) {
  assert(prompt.includes('[只读上下文引用'));
  assert(prompt.includes('source.rs'));
  assert(prompt.includes('移交说明'));
  assert(prompt.includes('phase-task'));
}
const session = 'aabbccdd-1234-4234-8234-aabbccddeeff';
if (args[0] === '--mode') {
  assert.equal(args[args.indexOf('--thinking') + 1], 'high');
  assert(args.includes('--no-tools'));
  require('node:readline').createInterface({input: process.stdin}).on('line', line => {
    const command = JSON.parse(line);
    if (command.type === 'get_state') {
      emit({type:'response',id:command.id,success:true,data:{sessionId:session}});
    } else if (command.type === 'prompt') {
      assertContext(command.message);
      emit({type:'response',id:command.id,success:true});
      emit({type:'agent_start'});
      emit({type:'message_end',message:{role:'assistant',stopReason:'stop',content:[{type:'text',text:'phase-ok'}],usage:{input:11,output:4,totalTokens:15}}});
      emit({type:'agent_settled'});
    } else if (command.type === 'get_session_stats') {
      emit({type:'response',id:command.id,success:true});
    }
  });
  return;
}
const prompt = fs.readFileSync(0, 'utf8');
assertContext(prompt);
if (args.includes('exec')) {
  assert.deepEqual(args.slice(0, 5), ['--ask-for-approval', 'never', '-c', 'sandbox_mode="workspace-write"', 'exec']);
  assert.equal(args[args.indexOf('--effort') + 1], 'high');
  assert(args.includes('workspace-write'));
  emit({type:'thread.started',thread_id:session});
  emit({type:'turn.started'});
  emit({type:'item.started',item:{id:'untrusted-tool-id',type:'command_execution',command:'private-fixture-content'}});
  emit({type:'item.completed',item:{id:'untrusted-tool-id',type:'command_execution',exit_code:0,aggregated_output:'private-fixture-content'}});
  emit({type:'item.completed',item:{type:'agent_message',text:'phase-ok'}});
  emit({type:'turn.completed',usage:{input_tokens:11,output_tokens:4}});
} else {
  const mode = args[args.indexOf('--permission-mode')+1];
  assert.equal(mode, prompt.includes('phase-task-plan') ? 'plan' : 'acceptEdits');
  assert.equal(args[args.indexOf('--effort')+1], 'high');
  assert(!args.includes('--dangerously-skip-permissions'));
  if (mode === 'plan') assert.equal(args[args.indexOf('--tools')+1], 'Read,Grep,Glob');
  else assert(!args.includes('--tools'));
  emit({type:'system',subtype:'init',session_id:session});
  emit({type:'assistant',session_id:session,message:{content:[{type:'text',text:'phase-ok'}]}});
  emit({type:'result',subtype:'success',is_error:false,session_id:session,num_turns:1,usage:{input_tokens:11,output_tokens:4,total_tokens:15}});
}
