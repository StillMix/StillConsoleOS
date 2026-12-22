import assert from 'node:assert/strict'
import {readFile} from 'node:fs/promises'
import {runInNewContext} from 'node:vm'
import test from 'node:test'
const source=await readFile(new URL('download_state.js',import.meta.url),'utf8')+'\n'+await readFile(new URL('download_control.js',import.meta.url),'utf8')
function client({nested=false,appid=42}={}){
  let list=[{appid:String(appid),buildid:0,completed:false,active:true,paused:false,queue_index:0,downloaded_bytes:250,total_bytes:1000}],unregistered=0
  const calls=[];let callback,overviewCallback;const emit=()=>callback?.(true,structuredClone(nested?list.map(item_data=>({remote_client_id:'0',item_data})):list))
  const context={setTimeout:(fn,delay)=>setTimeout(fn,Math.min(delay,20)),clearTimeout,App:{BHasCurrentUser:()=>true,GetCurrentUser:()=>({strSteamID:'76561198000000000'})},appStore:{m_bIsInitialized:true,allApps:[{appid,BIsOwned:()=>true},{appid:73,BIsOwned:()=>true}]},SteamClient:{
    Downloads:{RegisterForDownloadItems:fn=>{callback=fn;fn(false,[]);setTimeout(emit,0);return{unregister(){unregistered++;callback=null}}},
      PauseAppUpdate:id=>{calls.push(['pause',id]);list[0].active=false;list[0].paused=true;emit()},
      ResumeAppUpdate:id=>{calls.push(['resume',id]);list[0].active=true;list[0].paused=false;emit()},
      RemoveFromDownloadList:id=>{calls.push(['unschedule',id]);list[0].active=false;list[0].queue_index=-1;emit()},
      EnableAllDownloads:()=>{throw Error('Never change other downloads')},
    },Installs:{GetInstallManagerInfo:async()=>({eInstallState:14,bIsBackupInstall:false}),OpenUninstallWizard:(ids,noPrompt)=>{calls.push(['cancel_partial',...ids,noPrompt]);list=[];emit()},ContinueInstall:()=>{throw Error('Never accept an EULA')}}}}
  if(nested) context.SteamClient.Downloads.RegisterForDownloadOverview=fn=>{overviewCallback=fn;return{unregister(){unregistered++;overviewCallback=null}}}
  return{calls,context,list,emit,emitRows:(...args)=>callback?.(...args),overview:data=>overviewCallback?.(data),close:()=>runInNewContext('globalThis.__stillConsoleDownloadState?.close?.()',context),unregistered:()=>unregistered,call:req=>runInNewContext(source+'\nstillConsoleDownload('+JSON.stringify({appid,account:'76561198000000000',initial_install:true,...req})+')',context)}
}
test('pause/resume target one AppID and report actual native state; a persistent subscription survives the initial empty callback',async()=>{
  const vm=client()
  assert.equal((await vm.call({op:'pause'})).status,'paused')
  assert.equal((await vm.call({op:'pause'})).status,'paused')
  assert.equal((await vm.call({op:'resume'})).status,'downloading')
  assert.deepEqual(vm.calls,[['pause',42],['resume',42]])
  assert.equal(vm.unregistered(),0);vm.close();assert.equal(vm.unregistered(),1)
})
test('string AppID and omitted false flags still identify the real unfinished download',async()=>{
  const vm=client();delete vm.list[0].completed;delete vm.list[0].paused
  vm.context.SteamClient.Downloads.PauseAppUpdate=id=>{
    vm.calls.push(['pause',id]);delete vm.list[0].active;vm.list[0].paused=true;vm.emit()
  }
  assert.equal((await vm.call({op:'pause'})).status,'paused')
  assert.deepEqual(vm.calls,[['pause',42]])
  vm.close()
})
test('one live source updates counters without resubscribing per command',async()=>{
  const vm=client()
  await vm.call({op:'pause'})
  const snapshot=()=>runInNewContext('stillConsoleDownloadSnapshot()',vm.context)
  assert.equal(snapshot().items[0].downloaded_bytes,250)
  vm.list[0].downloaded_bytes=500;vm.emit()
  assert.equal(snapshot().items[0].downloaded_bytes,500)
  assert.equal(snapshot().items[0].appid,42)
  assert.equal(vm.unregistered(),0)
  vm.close();assert.equal(vm.unregistered(),1)
})
test('VM 15100: nested client item_data, partial/empty updates and overview.progress never erase active state',async()=>{
  const vm=client({nested:true,appid:15100})
  const snapshot=()=>runInNewContext('stillConsoleDownloadSnapshot()',vm.context).items.find(item=>item.appid===15100)
  assert.equal((await vm.call({op:'resume'})).status,'downloading')
  vm.emitRows(false,[{remote_client_id:'0',item_data:{appid:73,active:true,downloaded_bytes:5,total_bytes:10}}])
  vm.emitRows(false,[])
  assert.equal(snapshot().active,true,'partial/empty callbacks cannot erase the active AppID')
  assert.equal((await vm.call({op:'pause'})).status,'paused')
  vm.emitRows(false,[{remote_client_id:'0',item_data:{appid:73,active:true,downloaded_bytes:5,total_bytes:10}}])
  vm.emitRows(false,[])
  assert.equal(snapshot().paused,true)
  assert.equal(snapshot().downloaded_bytes,250)
  vm.overview({remote_client_id:'0',update_appid:'15100',paused:true,progress:{downloaded_bytes:'500',total_bytes:'1000'}})
  assert.equal(snapshot().downloaded_bytes,500)
  vm.emitRows(false,[{remote_client_id:'0',item_data:{appid:'15100',downloaded_bytes:'550'}}])
  assert.equal(snapshot().downloaded_bytes,550)
  assert.equal(snapshot().paused,true,'counter-only delta must preserve the newer pause signal')
  vm.list[0].downloaded_bytes=600
  assert.equal((await vm.call({op:'resume'})).status,'downloading')
  assert.equal(snapshot().downloaded_bytes,600)
  vm.emitRows(false,[{remote_client_id:'999',item_data:{appid:15100,active:true,downloaded_bytes:900}}])
  assert.equal(snapshot().downloaded_bytes,600,'remote client must not overwrite local bytes')
  vm.context.SteamClient.Downloads.RemoveFromDownloadList=id=>{vm.calls.push(['unschedule',id]);vm.emitRows(false,[])}
  assert.equal((await vm.call({op:'cancel'})).status,'pending','empty delta cannot confirm cancellation')
  assert.equal(snapshot().active,true)
  assert.equal(vm.calls.filter(call=>call[0]==='cancel_partial').length,0)
  vm.context.SteamClient.Downloads.RemoveFromDownloadList=id=>{
    vm.calls.push(['unschedule',id]);vm.emitRows(false,[])
    setTimeout(()=>vm.emitRows(false,[{remote_client_id:'0',item_data:{appid:'15100',active:false,paused:false,queue_index:-1}}]),5)
  }
  assert.equal((await vm.call({op:'cancel'})).status,'stopped')
  assert.equal(snapshot().active,false)
  assert.equal(snapshot().queue_index,-1)
  assert.deepEqual(vm.calls.slice(0,2),[['pause',15100],['resume',15100]])
  vm.close();assert.equal(vm.unregistered(),2)
})
test('15100 and system 228980 retain separate counters across overview switches',async()=>{
  const vm=client({nested:true,appid:15100})
  await vm.call({op:'resume'})
  const snapshot=()=>runInNewContext('stillConsoleDownloadSnapshot()',vm.context)
  vm.overview({remote_client_id:'0',update_appid:15100,paused:false,progress:{downloaded_bytes:400,total_bytes:1000},update_network_bytes_per_second:50})
  vm.overview({remote_client_id:'0',update_appid:228980,paused:false,progress:{downloaded_bytes:900,total_bytes:10000},update_network_bytes_per_second:700})
  const game=snapshot().items.find(item=>item.appid===15100)
  assert.equal(game.downloaded_bytes,400)
  assert.equal(game.total_bytes,1000)
  assert.equal(game.bytes_per_second,undefined,'never use redistributable throughput for the game')
  const system=snapshot().items.find(item=>item.appid===228980)
  assert.equal(system.downloaded_bytes,900)
  assert.equal(system.bytes_per_second,700)
  vm.overview({remote_client_id:'0',update_appid:15100,progress:{downloaded_bytes:500}})
  assert.equal(snapshot().items.find(item=>item.appid===15100).total_bytes,1000)
  vm.close()
})
test('real seven-entry progress records survive normalization; zero sample advances to nonzero',async()=>{
  const vm=client({nested:true,appid:15100});await vm.call({op:'resume'})
  const progress=Array.from({length:7},()=>({bytes_in_progress:0,bytes_total:0,estimated_time_remaining_sec:0}))
  vm.overview({remote_client_id:'0',update_appid:15100,paused:false,progress,overall_estimated_time_remaining_sec:5,update_network_bytes_per_second:100})
  const snapshot=()=>runInNewContext('stillConsoleDownloadSnapshot()',vm.context)
  assert.equal(snapshot().diagnostics[0].nonzero,false)
  progress[3]={bytes_in_progress:400,bytes_total:1000,estimated_time_remaining_sec:6}
  vm.overview({remote_client_id:'0',update_appid:15100,paused:false,progress,overall_estimated_time_remaining_sec:6,update_network_bytes_per_second:100})
  const wire=JSON.parse(JSON.stringify(snapshot()))
  assert.equal(wire.diagnostics[0].raw.progress[3].bytes_in_progress,400)
  assert.equal(wire.diagnostics[0].nonzero,true)
  assert.deepEqual(wire.items.find(item=>item.appid===15100).progress_entries[3],{index:3,downloaded_bytes:400,total_bytes:1000,seconds_remaining:6})
  vm.close()
})
test('pause fallback confirms a stopped queue entry even with byte counters unavailable',async()=>{
  const vm=client();delete vm.list[0].downloaded_bytes;delete vm.list[0].total_bytes
  vm.context.SteamClient.Downloads.PauseAppUpdate=id=>vm.calls.push(['pause',id])
  assert.equal((await vm.call({op:'pause'})).status,'paused')
  assert.deepEqual(vm.calls,[['pause',42],['unschedule',42]])
  vm.close()
})
test('explicit cancellation removes only an incomplete initial install',async()=>{
  const vm=client()
  assert.equal((await vm.call({op:'cancel'})).status,'stopped')
  assert.deepEqual(vm.calls,[['unschedule',42],['cancel_partial',42,true]])
  assert.equal(vm.unregistered(),0);vm.close();assert.equal(vm.unregistered(),1)
})
test('an installed game is never uninstalled when cancelling an update',async()=>{
  const vm=client();vm.list[0].buildid=777
  assert.equal((await vm.call({op:'cancel'})).status,'stopped')
  assert.deepEqual(vm.calls,[['unschedule',42]])
})
test('cancelling a partial download cannot replace another Steam EULA',async()=>{
  const vm=client();vm.context.SteamClient.Installs.GetInstallManagerInfo=async()=>({eInstallState:8})
  assert.equal((await vm.call({op:'cancel'})).code,'steam_required')
  assert.equal(vm.calls.length,0)
})
test('resume cannot advance a download while an EULA is outstanding',async()=>{
  const vm=client();vm.list[0].paused=true;vm.list[0].active=false
  vm.context.SteamClient.Installs.GetInstallManagerInfo=async()=>({eInstallState:8})
  assert.equal((await vm.call({op:'resume'})).code,'steam_required')
  assert.equal(vm.calls.length,0)
})
for(const op of ['pause','resume','cancel']) test(`${op} rejects completed/foreign downloads without mutation`,async()=>{
  const vm=client();vm.list[0].completed=true
  assert.equal((await vm.call({op})).ok,false)
  vm.list[0].completed=false;vm.list[0].appid=73
  assert.equal((await vm.call({op})).ok,false)
  assert.equal(vm.calls.length,0)
})
