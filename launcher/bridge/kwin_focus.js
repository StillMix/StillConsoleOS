// One-shot KWin 6 script. No window rules, handlers, keepAbove or settings.
// API reference: https://develop.kde.org/docs/plasma/kwin/api/
function stillConsoleFocus(request) {
  const active = workspace.activeWindow;
  const caption = window => String(window.caption || '');
  const app = window => String(window.resourceClass || '').toLowerCase();
  const consoleWindow = window => window && !window.deleted && !window.modal &&
    /^StillConsole OS(?:$|\s[-—–])/.test(caption(window)) &&
    /(?:firefox|chromium|chrome)/.test(app(window));
  const identity = window => ({id:String(window.internalId), pid:Number(window.pid), app:app(window)});
  if (request.op === 'capture') {
    return consoleWindow(active) ? {ok:true, target:identity(active)} : {ok:false, reason:'console_not_active'};
  }
  const target = workspace.windowList().find(window => String(window.internalId) === request.target.id);
  if (!consoleWindow(target) || Number(target.pid) !== request.target.pid || app(target) !== request.target.app) {
    return {ok:false, attempted:false, restored:false, reason:'window_changed'};
  }
  if(active && /(?:^|\.)steam(?:webhelper)?$/.test(app(active)) && active.modal) {
    return {ok:false,attempted:false,restored:false,reason:'steam_dialog'};
  }
  if (request.op!=='return' && active !== target && (!active || !/(?:^|\.)steam(?:webhelper)?$/.test(app(active)))) {
    return {ok:false, attempted:false, restored:false, reason:'focus_changed'};
  }
  workspace.activeWindow = target;
  return {ok:true, attempted:true, restored:workspace.activeWindow === target};
}
