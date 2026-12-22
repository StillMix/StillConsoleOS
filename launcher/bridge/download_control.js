// Native API signatures only, not copied implementation:
// https://github.com/SteamDeckHomebrew/decky-frontend-lib/blob/main/src/globals/steam-client/Downloads.ts
async function stillConsoleDownload(request) {
  const steam=globalThis.SteamClient, app=globalThis.App, store=globalThis.appStore;
  const error=code=>({ok:false,appid:request.appid,code});
  const owned=()=>app?.BHasCurrentUser?.()===true && app.GetCurrentUser()?.strSteamID===request.account &&
    store?.m_bIsInitialized===true && store.allApps?.some(item=>item.appid===request.appid && item.BIsOwned?.()===true);
  if(!owned()) return error('account_or_license_changed');
  const downloads=steam?.Downloads;
  if(typeof downloads?.RegisterForDownloadItems!=='function') return error('download_api_unavailable');
  const state=stillConsoleDownloadState();
  const deadline=Date.now()+5000;
  const remaining=()=>Math.max(0,deadline-Date.now());
  if(!state || state.account!==request.account) return error('account_or_license_changed');
  const unfinished=item=>item && item.downloaded_bytes<item.total_bytes;
  const paused=item=>item && item.active!==true && item.completed!==true && (item.paused===true || item.queue_index===-1);
  const active=item=>item && item.completed!==true && (item.active===true || paused(item) || item.queue_index>=0 || unfinished(item));
  await state.wait(()=>active(state.item(request.appid)),2500);
  if(!owned()) return error('account_or_license_changed');
  let item=state.item(request.appid);
  if(!active(item)) return {...error('download_not_active'),detail:{source_available:state.seen,revision:state.revision,appids:[...state.items.keys()].slice(0,20),shape:state.trace}};
  if(request.op==='pause' && paused(item)) return {ok:true,appid:request.appid,status:'paused'};
  if(request.op==='resume' && item.active===true && !paused(item)) return {ok:true,appid:request.appid,status:'downloading'};
  const removingPartial=request.op==='cancel' && request.initial_install===true && item.buildid===0;
  if(request.op==='resume' || removingPartial) {
    if(typeof steam.Installs?.GetInstallManagerInfo!=='function') return error('download_api_unavailable');
    const manager=await Promise.race([steam.Installs.GetInstallManagerInfo(),new Promise(resolve=>setTimeout(()=>resolve(null),1000))]);
    if(!manager || ![0,14,15,16].includes(manager.eInstallState) || manager.bIsBackupInstall===true) return error('steam_required');
    item=state.item(request.appid);
    if(!active(item) || (removingPartial && item.buildid!==0)) return error('download_not_active');
  }
  let method;
  if(request.op==='pause') method=()=>downloads.PauseAppUpdate(request.appid);
  else if(request.op==='resume') method=()=>downloads.ResumeAppUpdate(request.appid);
  else if(request.op==='cancel') {
    // Stop the selected queue entry first. Empty delta callbacks never prove
    // removal; partial-file cleanup follows only a confirmed stopped entry.
    method=()=>downloads.RemoveFromDownloadList(request.appid);
  } else return error('invalid_operation');
  const available=request.op==='pause' ? typeof downloads.PauseAppUpdate==='function' :
    request.op==='resume' ? typeof downloads.ResumeAppUpdate==='function' :
    typeof downloads.RemoveFromDownloadList==='function';
  if(!available) return error('download_api_unavailable');
  if(!owned()) return error('account_or_license_changed');
  const revision=state.revision;
  if(!active(state.item(request.appid))) return error('download_not_active');
  method();
  const confirmed=()=>{
    if(state.revision<=revision) return false;
    const current=state.item(request.appid);
    if(!current || current.revision<=revision) return false;
    if(request.op==='cancel') return current.active!==true && current.queue_index===-1;
    if(request.op==='pause') return paused(current);
    return current && !paused(current) && (current.active===true || current.queue_index>=0);
  };
  await state.wait(confirmed,Math.min(2500,remaining()));
  if(!owned()) return error('account_or_license_changed');
  if(request.op==='pause' && !confirmed() && remaining()>0 && typeof downloads.RemoveFromDownloadList==='function' && active(state.item(request.appid))) {
    // Some clients implement PauseAppUpdate as a no-op. Unqueue only this
    // AppID, keeping partial files, then wait for the real stopped state.
    downloads.RemoveFromDownloadList(request.appid);
    await state.wait(confirmed,Math.min(1500,remaining()));
    if(!owned()) return error('account_or_license_changed');
  }
  const current=state.item(request.appid);
  const status=!confirmed() ? 'pending' : request.op==='pause' ? 'paused' : request.op==='resume' ? 'downloading' : current ? 'stopped' : 'cancelled';
  if(request.op==='cancel' && status==='stopped' && remaining()>1000 && removingPartial && current.buildid===0 && typeof steam.Installs?.OpenUninstallWizard==='function') {
    try {
      const manager=await Promise.race([steam.Installs.GetInstallManagerInfo(),new Promise(resolve=>setTimeout(()=>resolve(null),1000))]);
      const latest=state.item(request.appid);
      if(owned() && manager && [0,14,15,16].includes(manager.eInstallState) && manager.bIsBackupInstall!==true && latest?.buildid===0 && latest.active!==true && latest.queue_index===-1 && latest.completed!==true) steam.Installs.OpenUninstallWizard([request.appid],true);
    } catch(error) {console.error('[StillConsole partial cleanup]',error);}
  }
  const flags=value=>value ? {active:value.active??null,paused:value.paused??null,completed:value.completed??null,queue_index:value.queue_index??null,revision:value.revision} : null;
  return {ok:true,appid:request.appid,status,revision:state.revision,...(status==='pending'?{detail:{before:flags(item),after:flags(state.item(request.appid)),source:state.trace}}:{})};
}
