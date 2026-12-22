import { readFile } from 'node:fs/promises'
import { runInNewContext } from 'node:vm'
import test from 'node:test'
import assert from 'node:assert/strict'

const source = await readFile(new URL('install_session.js', import.meta.url), 'utf8')
function client() {
  let account = '76561198000000000'
  const calls = []
  let callback = null
  const folders = [0, 1].map(index => ({ nFolderIndex:index, bIsMounted:true, bIsDefaultFolder:index===0, nFreeSpace:5000, strUserLabel:`Disk ${index}` }))
  const info = { eInstallState:0, currentAppID:0, rgApps:[], iInstallFolder:0, nDiskSpaceRequired:1000, nDiskSpaceAvailable:5000, eAppError:0, bCanChangeInstallFolder:true, bIsBackupInstall:false }
  const context = {
    clearTimeout,
    setTimeout: (callback, time) => { const timer=setTimeout(callback,time); timer.unref(); return timer },
    console:{info(){}},
    App:{BHasCurrentUser:()=>true,GetCurrentUser:()=>({strSteamID:account})},
    appStore:{m_bIsInitialized:true,allApps:[{appid:42,BIsOwned:()=>true},{appid:73,BIsOwned:()=>true}]},
    SteamClient:{
      InstallFolder:{GetInstallFolders:async()=>structuredClone(folders)},
      Installs:{
        GetInstallManagerInfo:async()=>structuredClone(info),
        OpenInstallWizard:ids=>{calls.push(['open',ids]);info.eInstallState=7;info.rgApps=ids.map(nAppID=>({nAppID}));callback?.(structuredClone(info))},
        RegisterForShowInstallWizard:fn=>{callback=fn;return {unregister(){callback=null}}},
        SetAppList:ids=>{calls.push(['list',ids]);info.rgApps=ids.map(nAppID=>({nAppID}))},
        SetInstallFolder:index=>{calls.push(['disk',index]);info.iInstallFolder=index},
        ContinueInstall:()=>{calls.push(['continue']);info.eInstallState=9},
        CancelInstall:()=>{calls.push(['cancel']);info.eInstallState=16},
      },
    },
  }
  const invoke = async request => runInNewContext(source + '\nstillConsoleInstall(' + JSON.stringify({account,appid:42,ticket:'one-use-confirmation',...request}) + ')',context)
  return {context,calls,folders,info,invoke,emit:data=>callback?.(data),setAccount:value=>{account=value},
    continued:()=>calls.filter(([name])=>name==='continue').length}
}
async function prepared() {
  const vm=client()
  const waiting=await vm.invoke({op:'plan',folder:1})
  assert.equal(waiting.trigger_uri,true)
  await vm.invoke({op:'uri_started',ticket:waiting.ticket})
  vm.info.rgApps=[{nAppID:42}];vm.info.eInstallState=7
  const plan=await vm.invoke({op:'plan',folder:1,ticket:waiting.ticket,poll:true})
  assert.equal(plan.status,'ready')
  return {vm,plan,confirm:extra=>vm.invoke({op:'confirm',folder:plan.folder,ticket:plan.ticket,...extra})}
}

test('opening and selecting disks never starts a download; explicit confirmation starts once',async()=>{
  const {vm,plan,confirm}=await prepared()
  assert.equal(plan.required_bytes,1000)
  assert.equal(plan.folder,1)
  assert.equal(vm.continued(),0)
  const [first,second]=await Promise.all([confirm(),confirm()])
  assert.equal(first.status,'requested')
  assert.equal(second.ok,false)
  assert.equal(vm.continued(),1)
  assert.equal((await confirm()).ok,false)
})
for (const state of [0,1,2,3,4,5,6,8,9,10,11,12,13,14,15,16,99]) test(`state ${state} never advances protected or unknown steps`,async()=>{
  const {vm,confirm}=await prepared()
  vm.info.eInstallState=state
  assert.equal((await confirm()).ok,false)
  assert.equal(vm.continued(),0)
})
for (const mutation of [
  vm=>{vm.info.rgApps=[{nAppID:73}]},
  vm=>{vm.info.rgApps=[{nAppID:42},{nAppID:73}]},
  vm=>{vm.info.rgApps=[]},
  vm=>{vm.info.currentAppID=73},
  vm=>{vm.info.iInstallFolder=0},
  vm=>{vm.folders[1].bIsMounted=false},
  vm=>{vm.folders[1].nFreeSpace=10},
  vm=>{vm.info.nDiskSpaceAvailable=10},
  vm=>{vm.info.nDiskSpaceRequired=1100},
  vm=>{vm.info.nDiskSpaceRequired=0},
  vm=>{vm.info.eAppError=1},
  vm=>{vm.info.bIsBackupInstall=true},
  vm=>{vm.context.appStore.allApps[0].BIsOwned=()=>false},
  vm=>{vm.setAccount('76561198000000001')},
  vm=>{vm.context.__stillConsoleInstallSession.expires=0},
]) test(`changed precondition is rejected: ${mutation.toString()}`,async()=>{
  const {vm,confirm}=await prepared()
  mutation(vm)
  // Use the original account so an account switch is detected, not adopted.
  assert.equal((await confirm({account:'76561198000000000'})).ok,false)
  assert.equal(vm.continued(),0)
})
test('foreign tickets and AppIDs cannot continue or cancel another wizard',async()=>{
  const {vm,confirm}=await prepared()
  assert.equal((await confirm({ticket:'foreign'})).ok,false)
  assert.equal((await confirm({appid:73})).ok,false)
  await vm.invoke({op:'cancel',ticket:'foreign'})
  assert.ok(!vm.calls.some(([name])=>name==='cancel'))
  await vm.invoke({op:'cancel'})
  assert.ok(vm.calls.some(([name])=>name==='cancel'))
  assert.equal((await confirm()).ok,false)
  assert.equal(vm.continued(),0)
})
test('EULA returned by the first ContinueInstall is never automatically accepted',async()=>{
  const {vm,confirm}=await prepared()
  vm.context.SteamClient.Installs.ContinueInstall=()=>{vm.calls.push(['continue']);vm.info.eInstallState=8}
  assert.equal((await confirm()).status,'steam_required')
  assert.equal((await confirm()).ok,false)
  assert.equal(vm.continued(),1)
})
test('an unrelated native wizard is not replaced',async()=>{
  const vm=client()
  vm.info.eInstallState=7;vm.info.rgApps=[{nAppID:73}]
  assert.equal((await vm.invoke({op:'plan'})).ok,false)
  assert.equal(vm.calls.length,0)
})

test('URI trigger waits for real rgApps data without using OpenInstallWizard or event hooks',async()=>{
  const vm=client()
  vm.context.SteamClient.Installs.OpenInstallWizard=()=>{throw new Error('Forbidden OpenInstallWizard')}
  vm.context.SteamClient.Installs.RegisterForShowInstallWizard=()=>{throw new Error('Forbidden listener replacement')}
  const first=await vm.invoke({op:'plan'})
  assert.equal(first.status,'preparing');assert.equal(first.trigger_uri,true)
  assert.equal((await vm.invoke({op:'confirm',folder:0})).ok,false)
  await vm.invoke({op:'uri_started',ticket:first.ticket})
  assert.equal((await vm.invoke({op:'plan',ticket:first.ticket,poll:true})).status,'preparing')
  assert.equal(vm.continued(),0)
  vm.info.rgApps=[{nAppID:42}];vm.info.eInstallState=7
  const ready=await vm.invoke({op:'plan',ticket:first.ticket,poll:true})
  assert.equal(ready.status,'ready')
  assert.equal(vm.calls.filter(([name])=>name==='open'||name==='list').length,0)
  assert.equal(vm.continued(),0)
  assert.equal((await vm.invoke({op:'confirm',folder:0})).status,'requested')
  assert.equal(vm.continued(),1)
})
test('ready-looking data without a sent URI cannot permit confirmation',async()=>{
  const vm=client()
  const plan=await vm.invoke({op:'plan'})
  vm.info.eInstallState=7;vm.info.rgApps=[{nAppID:42}]
  assert.equal((await vm.invoke({op:'plan',ticket:plan.ticket,poll:true})).status,'preparing')
  assert.equal((await vm.invoke({op:'confirm',folder:0,ticket:plan.ticket})).ok,false)
  assert.equal(vm.continued(),0)
})
test('foreign rgApps cannot unlock installation after URI dispatch',async()=>{
  const vm=client()
  const plan=await vm.invoke({op:'plan'})
  await vm.invoke({op:'uri_started',ticket:plan.ticket})
  vm.info.rgApps=[{nAppID:73}];vm.info.eInstallState=7
  assert.equal((await vm.invoke({op:'plan',ticket:plan.ticket,poll:true})).ok,false)
  assert.equal(vm.continued(),0)
})
for(const state of [2,3,4,6,8,13,15]) test(`foreground permission is denied for Steam state ${state}`,async()=>{
  const {vm}=await prepared()
  vm.info.eInstallState=state
  assert.equal((await vm.invoke({op:'focus_check',folder:1})).ok,false)
  assert.equal(vm.continued(),0)
})
test('rgApps maps must identify only the exact selected AppID',async()=>{
  const {vm,confirm}=await prepared()
  vm.info.rgApps={'42':{nAppID:42}}
  assert.equal((await confirm()).status,'requested')
  const other=await prepared()
  other.vm.info.rgApps={'42':{nAppID:73}}
  assert.equal((await other.confirm()).ok,false)
  assert.equal(other.vm.continued(),0)
})
test('cancelled metadata from another game stays pending and cannot be confirmed',async()=>{
  const vm=client()
  vm.info.eInstallState=16;vm.info.rgApps=[{nAppID:73}];vm.info.currentAppID=73
  const plan=await vm.invoke({op:'plan'})
  await vm.invoke({op:'uri_started',ticket:plan.ticket})
  assert.equal((await vm.invoke({op:'plan',ticket:plan.ticket,poll:true})).status,'preparing')
  assert.equal((await vm.invoke({op:'confirm',folder:0})).ok,false)
  assert.equal(vm.continued(),0)
})
test('a ticket changed during preflight cannot continue',async()=>{
  const {vm,confirm}=await prepared()
  vm.context.SteamClient.InstallFolder.GetInstallFolders=async()=>{
    vm.context.__stillConsoleInstallSession.ticket='changed-after-user-confirmation'
    return structuredClone(vm.folders)
  }
  assert.equal((await confirm()).ok,false)
  assert.equal(vm.continued(),0)
})
test('download focus is allowed only after the same confirmed wizard completes',async()=>{
  const {vm,confirm}=await prepared()
  const check=extra=>vm.invoke({op:'download_focus_check',folder:1,...extra})
  assert.equal((await check()).ok,false)
  await confirm()
  for(const state of [0,1,2,3,4,5,6,7,8,9,10,11,12,13,15,16,99]) {
    vm.info.eInstallState=state
    assert.equal((await check()).ok,false,`must not cover state ${state}`)
  }
  vm.info.eInstallState=14
  assert.equal((await check()).status,'download_focus_safe')
  assert.equal((await check({ticket:'foreign'})).ok,false)
  assert.equal((await check({appid:73})).ok,false)
  vm.info.rgApps=[{nAppID:73}]
  assert.equal((await check()).ok,false)
  vm.info.rgApps=[{nAppID:42}];vm.info.iInstallFolder=0
  assert.equal((await check()).ok,false)
  vm.info.iInstallFolder=1;vm.info.eAppError=1
  assert.equal((await check()).ok,false)
  vm.info.eAppError=0;vm.context.__stillConsoleInstallSession.downloadFocusExpires=0
  assert.equal((await check()).ok,false)
  assert.equal(vm.continued(),1,'observing completion never advances EULA or retries ContinueInstall')
})
test('cancel after ContinueInstall declines EULA and invalidates confirmation/focus without accepting it',async()=>{
  const {vm,confirm}=await prepared()
  vm.context.SteamClient.Installs.ContinueInstall=()=>{vm.calls.push(['continue']);vm.info.eInstallState=8}
  assert.equal((await confirm()).status,'steam_required')
  assert.equal((await vm.invoke({op:'cancel',ticket:'foreign'})).ok,false)
  assert.equal(vm.calls.filter(([name])=>name==='cancel').length,0)
  const result=await vm.invoke({op:'cancel'})
  assert.equal(result.status,'cancelled')
  assert.equal(result.wizard_cancelled,true)
  assert.equal(vm.info.eInstallState,16)
  assert.equal(vm.calls.filter(([name])=>name==='cancel').length,1)
  assert.equal(vm.continued(),1)
  assert.equal((await confirm()).ok,false)
  assert.equal((await vm.invoke({op:'download_focus_check',folder:1})).ok,false)
})
