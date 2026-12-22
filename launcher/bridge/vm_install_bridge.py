"""Private Unix socket transport, started only inside the temporary VM CDP session."""
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import socketserver
import subprocess
import threading
import time
import temporary_cdp_probe as cdp
import kwin_focus

SOURCE = Path(__file__).with_name('install_session.js').read_text()
GAME_SOURCE = Path(__file__).with_name('game_session.js').read_text()
DOWNLOAD_SOURCE = Path(__file__).with_name('download_control.js').read_text()


def window_command(tool, *args):
    return subprocess.run([tool, *args], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                          text=True, timeout=.5, check=True).stdout.strip()


def capture_console_window():
    # Existing VM tools only. Never install packages, change WM settings, or
    # activate arbitrary windows: capture only the currently active StillConsole.
    if cdp.STEAM and os.environ.get('XDG_SESSION_TYPE') == 'wayland' and 'KDE' in os.environ.get('XDG_CURRENT_DESKTOP', '').upper():
        return kwin_focus.capture()
    for name in ('kdotool', 'xdotool'):
        tool = shutil.which(name)
        if not tool:
            continue
        try:
            identity = window_command(tool, 'getactivewindow')
            if identity == '0' or not re.fullmatch(r'(?:[0-9]+|\{?[0-9a-fA-F-]{36}\}?)', identity):
                continue
            if 'StillConsole' in window_command(tool, 'getwindowname', identity):
                return tool, identity
        except (OSError, subprocess.SubprocessError):
            pass
    return None


def restore_console_window(window, returning=False):
    if window is None:
        return {'attempted': False, 'restored': False, 'reason': 'window_control_unavailable'}
    tool, identity = window
    if tool == 'kwin-dbus':
        return kwin_focus.restore(identity, returning=returning)
    try:
        if 'StillConsole' not in window_command(tool, 'getwindowname', identity):
            return {'attempted': False, 'restored': False, 'reason': 'window_changed'}
        window_command(tool, 'windowactivate', identity)
        return {'attempted': True, 'restored': window_command(tool, 'getactivewindow') == identity}
    except (OSError, subprocess.SubprocessError):
        return {'attempted': True, 'restored': False, 'reason': 'activation_unavailable'}


class InstallBridge:
    def __init__(self, path):
        self.lock = threading.Lock()
        self.debug = None
        self.last_states = {}
        self.sessions = {}
        self.games = {}

        bridge = self

        class Handler(socketserver.StreamRequestHandler):
            def handle(self):
                self.connection.settimeout(8)
                request = {}
                try:
                    request = json.loads(self.rfile.readline(8193))
                    if request.get('op') not in ('plan', 'confirm', 'cancel', 'pause', 'resume','game_prepare','game_focus','game_return'):
                        raise ValueError('invalid operation')
                    with bridge.lock:
                        cdp.assert_loopback(cdp.bindings())
                        if not bridge.debug:
                            result = {'ok': False, 'code': 'client_unavailable'}
                        else:
                            result = bridge.execute(request)
                    state = {key: result.get(key) for key in ('ok', 'code', 'appid', 'status', 'folder', 'can_install', 'detail', 'foreground')}
                    signature = json.dumps(state, sort_keys=True)
                    if bridge.last_states.get(request.get('appid')) != signature:
                        bridge.last_states[request.get('appid')] = signature
                        print(json.dumps({'install_bridge': {key: value for key, value in result.items() if key != 'ticket'}}, ensure_ascii=False), flush=True)
                except (OSError, ValueError, cdp.Blocked) as error:
                    result = {'ok': False, 'code': 'client_unavailable', 'detail': {'error': type(error).__name__}}
                    signature = json.dumps(result, sort_keys=True)
                    if bridge.last_states.get(request.get('appid')) != signature:
                        bridge.last_states[request.get('appid')] = signature
                        print(json.dumps({'install_bridge': result}), flush=True)
                self.wfile.write(json.dumps(result, ensure_ascii=False).encode() + b'\n')

        self.server = socketserver.UnixStreamServer(str(path), Handler)
        path.chmod(0o600)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    @staticmethod
    def call(debug, request):
        expression = SOURCE + '\n(async()=>{try{return await stillConsoleInstall(' + json.dumps(request) + ')}catch(error){console.error("[StillConsole install]",error);return {ok:false,code:"client_error"}}})()'
        result = cdp.evaluate(debug, expression)
        return result if isinstance(result, dict) else {'ok': False, 'code': 'unexpected_client_response'}

    def execute(self, request):
        if type(request.get('appid')) is not int or not 0 < request['appid'] <= 4294967295:
            return {'ok': False, 'code': 'invalid_appid'}
        if request['op'].startswith('game_'):
            return self.game_window(request)
        if request['op'] in ('pause', 'resume'):
            return self.download_control(self.debug, request)
        if request['op'] == 'plan':
            request['poll'] = bool(request.get('ticket'))
            if not request['poll']:
                request['ticket'] = secrets.token_urlsafe(24)
        ticket = request.get('ticket')
        session = self.sessions.get(ticket)
        debug = session['debug'] if session else self.debug
        if request['op'] == 'cancel':
            # Stop the focus observer before declining an EULA/cancelling. It
            # must never race a cancellation with a late completion activation.
            self.sessions.pop(ticket, None)
        captured_window = capture_console_window() if request['op'] == 'plan' and session is None else None
        result = self.call(debug, request)
        if request['op'] == 'cancel' and result.get('code') == 'download_control_required':
            return self.download_control(debug, request)
        if result.get('ok') is not True:
            return result
        if request['op'] == 'cancel' and result.get('wizard_cancelled') is True and session:
            result['foreground'] = restore_console_window(session['window'])
        if request['op'] == 'cancel' and result.get('status') == 'cancelling' and session:
            session.pop('download_watch', None)
            session['cancel_watch'] = dict(request)
            session['cancel_deadline'] = time.monotonic() + 15
            self.sessions[ticket] = session
            return result
        if request['op'] == 'plan':
            if session is None:
                session = {'debug': debug, 'window': captured_window, 'focus_done': False}
                self.sessions[ticket] = session
            if result.pop('trigger_uri', False):
                # This exact URI was proven in the VM. Fixed argv; no shell.
                subprocess.Popen([cdp.STEAM, '-silent', f"steam://install/{request['appid']}"],
                                 stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                acknowledgement = self.call(debug, {**request, 'op': 'uri_started'})
                if acknowledgement.get('ok') is not True:
                    return acknowledgement
                result['detail']['uri_triggered'] = True
                # First readiness read immediately: don't deliberately leave
                # the ordinary wizard visible until the next frontend poll.
                early = self.call(debug, {**request, 'poll': True})
                if early.get('ok') is True:
                    result = early
                elif early.get('detail'):
                    result['detail'] = early['detail']
                result.pop('trigger_uri', None)
            if result.get('status') == 'ready' and not session['focus_done']:
                # Never raise StillConsole over EULA/password/license/error steps.
                checked = self.call(debug, {**request, 'op': 'focus_check', 'folder': result['folder']})
                if checked.get('ok') is not True:
                    return checked
                result['foreground'] = restore_console_window(session['window'])
                session['focus_done'] = True
                result['context_locked'] = True
        elif request['op'] == 'confirm' and session and result.get('status') in ('requested', 'steam_required'):
            # Keep the captured window/context only for this consumed attempt.
            # No additional ContinueInstall calls; protected steps stay in Steam.
            session['download_watch'] = {**request, 'op': 'download_focus_check'}
            session['download_deadline'] = time.monotonic() + 120
            self.watch_download(ticket, session)
        elif request['op'] in ('confirm', 'cancel'):
            self.sessions.pop(ticket, None)
        return result

    @staticmethod
    def download_control(debug, request):
        expression = Path(__file__).with_name('download_state.js').read_text() + '\n' + DOWNLOAD_SOURCE + '\nstillConsoleDownload(' + json.dumps(request) + ')'
        result = cdp.evaluate(debug, expression)
        return result if isinstance(result, dict) else {'ok': False, 'appid': request['appid'], 'code': 'download_api_unavailable'}

    def watch_download(self, ticket, session):
        if time.monotonic() > session['download_deadline']:
            self.sessions.pop(ticket, None)
            return
        try:
            result = self.call(session['debug'], session['download_watch'])
            if result.get('ok') is True and result.get('status') == 'download_focus_safe' and result.get('appid') == session['download_watch']['appid']:
                result['foreground'] = restore_console_window(session['window'])
                if result['foreground'].get('reason') != 'steam_dialog':
                    self.sessions.pop(ticket, None)
            elif result.get('code') in ('confirmation_expired', 'account_or_license_changed'):
                self.sessions.pop(ticket, None)
        except (OSError, ValueError, cdp.Blocked):
            result = {'ok': False, 'appid': session['download_watch']['appid'], 'code': 'client_unavailable'}
        signature = json.dumps(result, sort_keys=True)
        if session.get('download_state') != signature:
            session['download_state'] = signature
            print(json.dumps({'install_bridge': result}, ensure_ascii=False), flush=True)

    def game_window(self, request):
        if type(request.get('attempt')) is not int or request['attempt']<=0:
            return {'ok':False,'code':'invalid_attempt'}
        key=(request['appid'],request['attempt'])
        if request['op']=='game_prepare':
            self.games[key]={'debug':self.debug,'window':capture_console_window()}
        session=self.games.get(key)
        if not session: return {'ok':False,'code':'attempt_unavailable'}
        expression=GAME_SOURCE+'\nstillConsoleGame('+json.dumps(request)+')'
        result=cdp.evaluate(session['debug'],expression)
        if not isinstance(result,dict): return {'ok':False,'code':'window_unavailable'}
        if result.get('ok') and request['op']=='game_return':
            result['foreground']=restore_console_window(session['window'],returning=True)
            if result['foreground'].get('reason')!='steam_dialog': self.games.pop(key,None)
        return result

    def update(self, debug):
        with self.lock:
            self.debug = debug
            for ticket, session in list(self.sessions.items()):
                if 'cancel_watch' in session:
                    if debug is None or time.monotonic() > session['cancel_deadline']:
                        self.sessions.pop(ticket, None)
                        continue
                    cdp.assert_loopback(cdp.bindings())
                    try:
                        result = self.call(session['debug'], session['cancel_watch'])
                        if result.get('code') == 'download_control_required':
                            self.download_control(session['debug'], session['cancel_watch'])
                            self.sessions.pop(ticket, None)
                        elif result.get('status') == 'cancelled':
                            restore_console_window(session['window'])
                            self.sessions.pop(ticket, None)
                        elif result.get('code') == 'account_or_license_changed':
                            self.sessions.pop(ticket, None)
                    except (OSError, ValueError, cdp.Blocked) as error:
                        if session.get('cancel_error') != type(error).__name__:
                            session['cancel_error'] = type(error).__name__
                            print(json.dumps({'install_bridge': {'appid': session['cancel_watch']['appid'], 'code': 'cancel_observation_unavailable'}}), flush=True)
                    continue
                if 'download_watch' not in session:
                    continue
                if debug is None:
                    self.sessions.pop(ticket, None)
                    continue
                cdp.assert_loopback(cdp.bindings())
                self.watch_download(ticket, session)

    def close(self):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(timeout=8)
        with self.lock:
            if self.debug:
                try:
                    cdp.evaluate(self.debug, 'globalThis.__stillConsoleDownloadState?.close?.(); null')
                except (OSError, ValueError, cdp.Blocked):
                    pass
