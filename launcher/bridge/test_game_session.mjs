import assert from 'node:assert/strict'
import {readFile} from 'node:fs/promises'
import {runInNewContext} from 'node:vm'
import test from 'node:test'
const source=await readFile(new URL('game_session.js',import.meta.url),'utf8')
function client(){
  const raised=[]
  let state=0,account='76561198000000000'
  const context={setTimeout:(fn,ms)=>setTimeout(fn,Math.min(ms,1)),App:{BHasCurrentUser:()=>true,GetCurrentUser:()=>({strSteamID:account})},appStore:{allApps:[{appid:42}]},SteamClient:{Installs:{GetInstallManagerInfo:async()=>({eInstallState:state,eAppError:0})},Apps:{RaiseWindowForGame:async id=>{raised.push(id);return 2}},Window:{BringToFront:()=>{throw Error('Must never raise Steam')}}}}
  const call=req=>runInNewContext(source+'\nstillConsoleGame('+JSON.stringify({appid:42,attempt:7,...req})+')',context)
  return{context,call,raised,setState:value=>state=value,setAccount:value=>account=value}
}
test('focus raises only the selected real AppID, never the Steam client',async()=>{
  const vm=client()
  assert.equal((await vm.call({op:'game_focus'})).ok,false)
  await vm.call({op:'game_prepare'})
  assert.equal((await vm.call({op:'game_focus'})).status,'game_window_focused')
  assert.deepEqual(vm.raised,[42])
  assert.equal((await vm.call({op:'game_return'})).status,'return_safe')
  assert.deepEqual(vm.raised,[42])
})
for(const result of [null,undefined,1,3]) test(`missing game window (${result}) never means a failed launch`,async()=>{
  const vm=client();let attempts=0
  vm.context.SteamClient.Apps.RaiseWindowForGame=async id=>{assert.equal(id,42);attempts++;return result}
  await vm.call({op:'game_prepare'})
  const focused=await vm.call({op:'game_focus'})
  assert.equal(focused.ok,true)
  assert.equal(focused.status,'focus_unavailable')
  assert.equal(focused.focused,false)
  assert.equal(attempts,3)
  assert.equal((await vm.call({op:'game_return'})).status,'return_safe')
})
test('absent focus API is nonfatal and does not raise Steam',async()=>{
  const vm=client();delete vm.context.SteamClient.Apps.RaiseWindowForGame
  await vm.call({op:'game_prepare'})
  assert.equal((await vm.call({op:'game_focus'})).status,'focus_unavailable')
  assert.equal((await vm.call({op:'game_return'})).status,'return_safe')
})
for(const state of [1,2,3,4,5,6,8,9,10,11,12,13,15]) test(`mandatory/unknown Steam state ${state} is not covered`,async()=>{
  const vm=client();await vm.call({op:'game_prepare'});vm.setState(state)
  assert.equal((await vm.call({op:'game_focus'})).code,'steam_required')
  assert.equal((await vm.call({op:'game_return'})).code,'steam_required')
  assert.equal(vm.raised.length,0)
})
test('old attempt and changed account cannot focus any window',async()=>{
  const vm=client();await vm.call({op:'game_prepare'})
  assert.equal((await vm.call({op:'game_focus',attempt:6})).ok,false)
  vm.setAccount('another-account')
  assert.equal((await vm.call({op:'game_return'})).ok,false)
  assert.equal(vm.raised.length,0)
})
