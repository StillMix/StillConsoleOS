// Window actions only. The backend authorizes them using fresh AppID log events.
async function stillConsoleGame(request) {
  const app=globalThis.App, store=globalThis.appStore, steam=globalThis.SteamClient;
  const games=globalThis.__stillConsoleGameWindows??=new Map();
  const key=`${request.appid}:${request.attempt}`;
  const error=code=>({ok:false,appid:request.appid,code});
  const signedIn=()=>app?.BHasCurrentUser?.()===true;
  if(!signedIn()) return error('steam_required');
  const account=app.GetCurrentUser()?.strSteamID;
  if(typeof account!=='string' || !/^[0-9]{17}$/.test(account)) return error('steam_required');
  if(request.op==='game_prepare') {
    if(!store?.allApps?.some(game=>game.appid===request.appid)) return error('appid_unavailable');
    games.set(key,{account});
    return {ok:true,appid:request.appid,status:'prepared'};
  }
  if(!games.has(key) || games.get(key).account!==account) return error('account_changed');
  const safe=async()=>{
    if(typeof steam?.Installs?.GetInstallManagerInfo!=='function') return false;
    const info=await Promise.race([steam.Installs.GetInstallManagerInfo(),new Promise(resolve=>setTimeout(()=>resolve(null),600))]);
    return signedIn() && app.GetCurrentUser()?.strSteamID===account && info && [0,7,14,16].includes(info.eInstallState) && info.eAppError===0;
  };
  if(!await safe()) return error('steam_required');
  if(request.op==='game_focus') {
    const unavailable=results=>({ok:true,appid:request.appid,status:'focus_unavailable',focused:false,results});
    if(typeof steam?.Apps?.RaiseWindowForGame!=='function') return unavailable([]);
    const results=[];
    for(let i=0;i<3;i++) {
      if(!await safe()) return error('steam_required');
      let raised=null;
      try {
        raised=await Promise.race([steam.Apps.RaiseWindowForGame(request.appid),new Promise(resolve=>setTimeout(()=>resolve(null),800))]);
      } catch(error) { console.error('[StillConsole focus]',error); }
      results.push(raised);
      // Decky App.ts: NotRunning=1, Success=2, Failure=3. API reference only.
      if(raised===2) return {ok:true,appid:request.appid,status:'game_window_focused'};
      if(i<2) await new Promise(resolve=>setTimeout(resolve,250));
    }
    // A window lookup is not a launch/status check. The AppID observer keeps
    // tracking running/exit even when this API cannot locate a game's window.
    return unavailable(results);
  }
  if(request.op==='game_return') return {ok:true,appid:request.appid,status:'return_safe'};
  return error('invalid_operation');
}
