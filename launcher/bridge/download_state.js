// Replaced on the next read in the temporary VM session, without restarting Steam.
function stillConsoleProgressFields(row) {
  const progress=row.progress && !Array.isArray(row.progress) && typeof row.progress==='object' ? row.progress : {};
  const choose=fields=>fields.map(field=>progress[field]??row[field]).find(value=>value!==undefined);
  return {
    progress_entries:Array.isArray(row.progress) ? row.progress.slice(0,7).map((entry,index)=>({index,downloaded_bytes:entry?.bytes_in_progress,total_bytes:entry?.bytes_total,seconds_remaining:entry?.estimated_time_remaining_sec})) : undefined,
    downloaded_bytes:choose(['update_bytes_downloaded','downloaded_bytes','bytes_downloaded']),
    total_bytes:choose(['update_bytes_to_download','total_bytes','bytes_to_download']),
    bytes_per_second:choose(['update_network_bytes_per_second','bytes_per_second','network_bytes_per_second']),
    seconds_remaining:choose(['overall_estimated_time_remaining_sec','update_seconds_remaining','seconds_remaining']),
  };
}
// Temporary, account-scoped subscription shared by catalog and controls.
// Only public download state is copied; no credentials or arbitrary object values.
function stillConsoleDownloadState() {
  const key='__stillConsoleDownloadState', app=globalThis.App, store=globalThis.appStore;
  const account=app?.BHasCurrentUser?.()===true ? app.GetCurrentUser()?.strSteamID : null;
  const close=state=>{for(const subscription of state?.subscriptions??[]) subscription?.unregister?.();};
  let state=globalThis[key];
  if(!account || !store?.m_bIsInitialized || (state && state.account!==account)) {
    close(state);delete globalThis[key];state=null;
  }
  if(!account || !store?.m_bIsInitialized) return null;
  if(state) return state;
  const id=value=>{
    if(typeof value==='string' && /^[1-9][0-9]*$/.test(value)) value=Number(value);
    return Number.isInteger(value) && value>0 && value<=4294967295 ? value : null;
  };
  const number=value=>{
    if(typeof value==='string' && /^(0|[1-9][0-9]*)$/.test(value)) value=Number(value);
    return typeof value==='number' && Number.isFinite(value) && value>=0 && value<=Number.MAX_SAFE_INTEGER ? value : null;
  };
  state={account,revision:0,items:new Map(),overview:null,overviews:new Map(),samples:new Map(),subscriptions:[],listeners:new Set(),seen:false,trace:{}};
  globalThis[key]=state;
  const notify=()=>{state.revision++;for(const listener of state.listeners) listener();};
  const shape=value=>Array.isArray(value) ? {type:'array',count:value.length,keys:value[0]&&typeof value[0]==='object'?Object.keys(value[0]).sort().slice(0,40):[],item_keys:Object.keys(value[0]?.item_data??{}).sort().slice(0,40)} :
    value && typeof value==='object' ? {type:'object',keys:Object.keys(value).sort().slice(0,40),progress_keys:Object.keys(value.progress??{}).sort().slice(0,40)} : {type:typeof value};
  const local=row=>row?.remote_client_id===undefined || row.remote_client_id===0 || row.remote_client_id==='0';
  const numericSample=(value,depth=0)=>{
    if(typeof value==='number' || typeof value==='boolean' || (typeof value==='string' && /^-?[0-9]+(?:\.[0-9]+)?$/.test(value))) return value;
    if(depth>3 || !value || typeof value!=='object') return null;
    if(Array.isArray(value)) return value.slice(0,7).map(item=>numericSample(item,depth+1));
    return Object.fromEntries(Object.entries(value).slice(0,24).map(([key,item])=>[key,numericSample(item,depth+1)]));
  };
  const body=row=>{
    if(!row || !local(row)) return [];
    const data=row.item_data??row;
    if(Array.isArray(data)) return data;
    if(data && typeof data==='object' && Object.keys(data).length && Object.keys(data).every(key=>id(key)!==null)) {
      return Object.entries(data).filter(([key,item])=>item && (item.appid===undefined || id(item.appid)===id(key))).map(([key,item])=>({...item,appid:item.appid??key}));
    }
    return data && typeof data==='object' ? [data] : [];
  };
  const rows=args=>{
    // Callback client IDs, when present, must identify this machine.
    if(typeof args[0]==='string' && args[0]!=='0') return null;
    const list=args.find(Array.isArray);
    if(list) return list;
    const object=args.find(value=>value && typeof value==='object');
    if(object instanceof Map) return [...object].map(([appid,item])=>({...item,appid:item.appid??appid}));
    if(object && Object.keys(object).every(key=>id(key)!==null)) return Object.entries(object).map(([appid,item])=>({...item,appid:item.appid??appid}));
    return null;
  };
  const steam=globalThis.SteamClient?.Downloads;
  if(typeof steam?.RegisterForDownloadItems==='function') state.subscriptions.push(steam.RegisterForDownloadItems((...args)=>{
    if(globalThis[key]!==state) return;
    state.trace.items=args.map(shape);
    const list=rows(args);if(!list) return;
    state.seen=true;
    for(const row of list.flatMap(body)) {
      const appid=id(row?.appid??row?.nAppID??row?.app_id);
      if(appid===null || !store.allApps?.some(game=>game.appid===appid && game.BIsOwned?.()===true)) continue;
      const item={...state.items.get(appid),appid,observed_at:Date.now(),revision:state.revision+1};
      for(const field of ['active','paused','completed']) if(typeof row[field]==='boolean') item[field]=row[field];
      const progress=row.progress && typeof row.progress==='object' ? row.progress : {};
      for(const field of ['buildid','downloaded_bytes','total_bytes']) {const value=number(row[field]??progress[field]);if(value!==null) item[field]=value;}
      const queue=typeof row.queue_index==='string' && /^(?:-1|0|[1-9][0-9]*)$/.test(row.queue_index) ? Number(row.queue_index) : row.queue_index;
      if(Number.isInteger(queue) && queue>=-1) {
        if(queue>=0 && item.queue_index===-1 && row.paused===undefined) item.paused=false;
        item.queue_index=queue;
      }
      if(['active','paused','completed'].some(field=>typeof row[field]==='boolean') || Number.isInteger(queue)) item.activity_revision=state.revision+1;
      if(row.active===true && row.completed===undefined) item.completed=false;
      if(row.active===true && row.paused===undefined) item.paused=false;
      if(row.active===undefined && (row.paused===true || queue===-1 || queue>0 || row.completed===true)) item.active=false;
      state.items.set(appid,item);
    }
    // Native callbacks contain deltas. An empty/unrelated event is not removal.
    state.itemsRevision=state.revision+1;notify();
  }));
  if(typeof steam?.RegisterForDownloadOverview==='function') state.subscriptions.push(steam.RegisterForDownloadOverview((...args)=>{
    if(globalThis[key]!==state) return;
    state.trace.overview=args.map(shape);
    if(typeof args[0]==='string' && args[0]!=='0') return;
    const row=args.find(value=>value && typeof value==='object' && !Array.isArray(value));
    if(!row || !local(row)) return;
    const appid=row.update_appid===undefined ? state.overview?.appid : id(row.update_appid);
    const overview={...state.overviews.get(appid),appid,observed_at:Date.now(),revision:state.revision+1};
    const progress=row.progress && typeof row.progress==='object' ? row.progress : {};
    const activityChanged=(typeof row.paused==='boolean' && row.paused!==overview.paused) ||
      (['None','Starting','Updating','Stopping'].includes(row.update_state) && row.update_state!==overview.state);
    if(typeof row.paused==='boolean') overview.paused=row.paused;
    if(['None','Starting','Updating','Stopping'].includes(row.update_state)) overview.state=row.update_state;
    if(activityChanged) overview.activity_revision=state.revision+1;
    for(const [field,raw] of Object.entries(stillConsoleProgressFields(row))) {
      if(field==='progress_entries' && Array.isArray(raw)) {
        overview.progress_entries=raw.map(entry=>({index:entry.index,downloaded_bytes:number(entry.downloaded_bytes),total_bytes:number(entry.total_bytes),seconds_remaining:number(entry.seconds_remaining)}));
        continue;
      }
      const value=number(raw);if(value!==null) overview[field]=value;
    }
    state.overviews.set(appid,overview);
    const previous=state.samples.get(appid);
    const nonzero=Array.isArray(row.progress) && row.progress.some(entry=>number(entry?.bytes_in_progress)>0);
    if([15100,228980].includes(appid) && Array.isArray(row.progress) && !previous?.nonzero) state.samples.set(appid,{
      appid,raw:{progress:numericSample(row.progress),bps:number(row.update_network_bytes_per_second),eta:number(row.overall_estimated_time_remaining_sec),percent:number(row.overall_percent_complete)},revision:state.revision+1,
      nonzero,
    });
    state.overview=overview;notify();
  }));
  state.close=()=>{close(state);if(globalThis[key]===state) delete globalThis[key];};
  state.item=appid=>{
    const item=state.items.get(appid), overview=state.overviews.get(appid);
    const current=state.overview?.appid===appid && overview?.state!=='None';
    if(!item && !overview) return null;
    const value={...item,appid};
    if(overview) {
      value.revision=Math.max(item?.revision??0,overview.revision);
      const newer=!item || overview.revision>=item.revision;
      for(const field of ['downloaded_bytes','total_bytes']) if(overview[field]!==undefined && (newer || value[field]===undefined)) value[field]=overview[field];
      if(overview.progress_entries && (newer || value.progress_entries===undefined)) value.progress_entries=overview.progress_entries;
      if(current && (overview.activity_revision??0)>=(item?.activity_revision??0)) {
        if(overview.paused===true) {value.paused=true;value.active=false;}
        else if(['Starting','Updating'].includes(overview.state)) {value.active=true;value.paused=false;value.completed=false;}
        else if(overview.state===undefined && overview.paused===false && (overview.downloaded_bytes<overview.total_bytes || overview.bytes_per_second>0)) {value.active=true;value.paused=false;value.completed=false;}
      }
      if(current && Date.now()-overview.observed_at<5000 && value.paused!==true) for(const field of ['bytes_per_second','seconds_remaining']) if(overview[field]!==undefined) value[field]=overview[field];
    }
    return value;
  };
  state.wait=async(predicate,timeout=3000)=>{
    if(predicate()) return true;
    let timer,listener;
    try {return await new Promise(resolve=>{
      listener=()=>{if(predicate()) resolve(true)};state.listeners.add(listener);
      timer=setTimeout(()=>resolve(false),timeout);
    });} finally {clearTimeout(timer);state.listeners.delete(listener);}
  };
  return state;
}
function stillConsoleDownloadSnapshot() {
  const state=stillConsoleDownloadState();
  if(!state) return {available:false,items:[]};
  const ids=new Set(state.items.keys());if(state.overview?.appid) ids.add(state.overview.appid);
  return {available:state.seen || !!state.overview,observed_at:Math.floor(Date.now()/1000),revision:state.revision,
    items:[...ids].map(id=>state.item(id)).filter(Boolean),trace:state.trace,
    diagnostics:[...state.samples.values()].map(sample=>({...sample,normalized:state.item(sample.appid)}))};
}
