"""One stock wizard vs one UI-context call; no Continue/accept/install actions."""
import json
import subprocess
import sys
import time
from urllib.parse import urlsplit
import temporary_cdp_probe as cdp

READ = r'''(async()=>{
  const api=globalThis.SteamClient?.Installs, store=globalThis.appStore, app=globalThis.App;
  let info=null;
  if(typeof api?.GetInstallManagerInfo==='function') {
    try {info=await Promise.race([api.GetInstallManagerInfo(),new Promise(resolve=>setTimeout(()=>resolve(null),1000))])} catch {}
  }
  const list=info?.rgApps??info?.rgAppIDs;
  const apps=Array.isArray(list)?list.map(item=>typeof item==='object'?item?.nAppID??item?.appid:item):list&&typeof list==='object'?Object.keys(list):[];
  const owned=store?.allApps?.find(game=>game.appid===APPID)?.BIsOwned?.();
  return {ui:typeof document==='object'&&!!document.body?.children.length,
    logged_in:typeof app?.BHasCurrentUser==='function'?app.BHasCurrentUser():null,
    owned:typeof owned==='boolean'?owned:null, can_open:typeof api?.OpenInstallWizard==='function',
    state:info?.eInstallState??null, apps, current:info?.currentAppID??null,
    required:info?.nDiskSpaceRequired??null, error:info?.eAppError??null};
})()'''


def targets():
    cdp.assert_loopback(cdp.bindings())
    with cdp.HTTP.open('http://127.0.0.1:8080/json/list', timeout=2) as response:
        return json.loads(response.read(2 * 1024 * 1024))


def main(appid):
    previous = {}
    baseline = set()
    seen = {}

    def observe(phase):
        states = {}
        for target in sorted(targets(), key=lambda item: item.get('title') != 'SharedJSContext'):
            debug = target.get('webSocketDebuggerUrl')
            if not debug:
                continue
            data = cdp.evaluate(debug, READ.replace('APPID', str(appid)))
            if not data or not data.get('can_open'):
                continue
            identity = target['id']
            label = (target.get('title', '')[:80], urlsplit(target.get('url', '')).path)
            states[identity] = (target, data)
            signature = json.dumps(data, sort_keys=True)
            if previous.get((phase, identity)) != signature:
                print(json.dumps({'phase': phase, 'context': label, **data}, ensure_ascii=False), flush=True)
                previous[(phase, identity)] = signature
            if phase == 'uri' and not seen and identity in baseline and [str(value) for value in data['apps']] == [str(appid)] and data['state'] == 7 and data['current'] in (0, appid) and (data['required'] or 0) > 0:
                seen[identity] = label
        return states

    with cdp.temporary_session(90):
        ready = time.monotonic() + 40
        states = {}
        while time.monotonic() < ready:
            try:
                states = observe('initial')
                if any(data.get('owned') is True for _, data in states.values()):
                    break
            except (OSError, ValueError):
                pass
            time.sleep(.5)
        if not any(data.get('owned') is True for _, data in states.values()):
            raise cdp.Blocked('Steam не подтвердил владение выбранной игрой; мастер не открывался.')
        if any(data['state'] not in (None, 0, 14, 15, 16) for _, data in states.values()):
            raise cdp.Blocked('В Steam уже открыт мастер; тест не заменяет его.')
        baseline.update(states)
        subprocess.Popen([cdp.STEAM, f'steam://install/{appid}'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        end = time.monotonic() + 10
        while time.monotonic() < end:
            states = observe('uri')
            if seen:
                break
            time.sleep(.5)
        if len(seen) != 1:
            raise cdp.Blocked('URI не подтвердил контекст с выбранным AppID. OpenInstallWizard не вызывался.')
        context = next(iter(seen))
        print(json.dumps({'locked_context': seen[context], 'appid': appid}, ensure_ascii=False), flush=True)
        print('Закройте штатный мастер крестиком, НЕ нажимая «Установить». Ожидание закрытия до 15 секунд.', flush=True)
        end = time.monotonic() + 15
        while time.monotonic() < end:
            states = observe('close')
            if context in states and states[context][1]['state'] in (0, 14, 15, 16):
                break
            time.sleep(.5)
        else:
            raise cdp.Blocked('Закрытие исходного мастера не подтверждено; второй вызов не выполнялся.')
        target = states[context][0]
        # No event subscription: the original Steam UI handles its own wizard.
        result = cdp.evaluate(target['webSocketDebuggerUrl'], f'(()=>{{SteamClient.Installs.OpenInstallWizard([{appid}]);return true}})()')
        if result is not True:
            raise cdp.Blocked('Вызов в подтверждённом UI-контексте не завершился.')
        end = time.monotonic() + 10
        matched = False
        while time.monotonic() < end:
            states = observe('ui_call')
            if context in states:
                data = states[context][1]
                matched |= data['state'] == 7 and [str(value) for value in data['apps']] == [str(appid)]
            time.sleep(.5)
        print(json.dumps({'comparison': {'appid': appid, 'uri_ready': True, 'ui_call_ready': matched, 'ContinueInstall_called': False}}), flush=True)


if __name__ == '__main__':
    try:
        value = sys.argv[1] if len(sys.argv) == 2 else ''
        if not value.isascii() or not value.isdecimal() or not 0 < int(value) <= 4294967295:
            raise cdp.Blocked('Нужен один числовой AppID принадлежащей вам неустановленной игры.')
        main(int(value))
    except KeyboardInterrupt:
        raise SystemExit(130)
    except cdp.Blocked as error:
        print(json.dumps({'blocker': str(error)}, ensure_ascii=False))
        raise SystemExit(1)
