import unittest
import threading
from unittest.mock import patch
import vm_install_bridge as bridge


class InstallTransportTests(unittest.TestCase):
    def client(self):
        client = object.__new__(bridge.InstallBridge)
        client.debug = 'verified-shared-context'
        client.sessions = {}
        client.games = {}
        return client

    def test_exact_uri_once_and_same_context_is_used_after_catalog_refresh(self):
        client = self.client()
        calls = []

        def call(debug, request):
            calls.append((debug, request['op']))
            self.assertEqual(debug, 'verified-shared-context')
            result = {'ok': True, 'appid': 382240}
            if request['op'] == 'plan':
                result.update(ticket=request['ticket'], folder=0, status='ready' if request['poll'] else 'preparing',
                              trigger_uri=not request['poll'], detail={'uri_triggered': request['poll']})
            elif request['op'] == 'download_focus_check':
                result.update(ok=False, code='steam_required')
            else:
                result['status'] = 'steam_required' if request['op'] == 'confirm' else 'focus_safe'
            return result

        with patch.object(client, 'call', side_effect=call), \
             patch.object(bridge.cdp, 'STEAM', '/unused/steam'), \
             patch.object(bridge, 'capture_console_window', return_value=('/unused/xdotool', '42')), \
             patch.object(bridge, 'restore_console_window', return_value={'restored': True}) as focus, \
             patch.object(bridge.subprocess, 'Popen') as start:
            first = client.execute({'op': 'plan', 'appid': 382240, 'account': 'public-id'})
            self.assertEqual(first['status'], 'ready')
            self.assertNotIn('trigger_uri', first)
            self.assertTrue(first['context_locked'])
            client.debug = 'another-context'
            ready = client.execute({'op': 'plan', 'appid': 382240, 'account': 'public-id', 'ticket': first['ticket']})
            self.assertEqual(ready['status'], 'ready')
            self.assertEqual(client.execute({'op': 'confirm', 'appid': 382240, 'account': 'public-id', 'ticket': first['ticket'], 'folder': 0})['status'], 'steam_required')
        self.assertEqual(start.call_count, 1)
        self.assertEqual(start.call_args.args[0], ['/unused/steam', '-silent', 'steam://install/382240'])
        self.assertNotIn('shell', start.call_args.kwargs)
        focus.assert_called_once()
        self.assertEqual([op for _, op in calls], ['plan', 'uri_started', 'plan', 'focus_check', 'plan', 'confirm', 'download_focus_check'])

    def test_protected_step_blocks_foreground_activation(self):
        client = self.client()
        client.sessions['ticket'] = {'debug': client.debug, 'window': ('/unused/xdotool', '42'), 'focus_done': False}
        with patch.object(client, 'call', side_effect=[{'ok': True, 'status': 'ready', 'folder': 0}, {'ok': False, 'code': 'steam_required'}]), \
             patch.object(bridge, 'restore_console_window') as focus:
            result = client.execute({'op': 'plan', 'appid': 382240, 'account': 'public-id', 'ticket': 'ticket'})
        self.assertFalse(result['ok'])
        focus.assert_not_called()

    def test_never_activates_a_renamed_or_foreign_window(self):
        with patch.object(bridge, 'window_command', return_value='Steam warning') as command:
            self.assertFalse(bridge.restore_console_window(('/unused/xdotool', '42'))['attempted'])
        command.assert_called_once_with('/unused/xdotool', 'getwindowname', '42')

    def test_no_window_tools_is_an_explicit_limitation_without_installing_anything(self):
        with patch.object(bridge.shutil, 'which', return_value=None), patch.object(bridge.cdp, 'STEAM', None):
            self.assertIsNone(bridge.capture_console_window())
        self.assertEqual(bridge.restore_console_window(None)['reason'], 'window_control_unavailable')

    def test_game_focus_and_exit_keep_exact_attempt_and_original_window(self):
        client=self.client()
        with patch.object(bridge,'capture_console_window',return_value=('kwin-dbus',{'id':'console'})), \
             patch.object(bridge.cdp,'evaluate',return_value={'ok':True}) as evaluate, \
             patch.object(bridge,'restore_console_window',return_value={'restored':True}) as restore:
            client.execute({'op':'game_prepare','appid':42,'attempt':1})
            client.debug='another-context'
            client.execute({'op':'game_focus','appid':42,'attempt':1})
            restore.assert_not_called()
            client.execute({'op':'game_return','appid':42,'attempt':1})
            restore.assert_called_once_with(('kwin-dbus',{'id':'console'}),returning=True)
            self.assertTrue(all(call.args[0]=='verified-shared-context' for call in evaluate.call_args_list))
            self.assertNotIn((42,1),client.games)

    def test_game_return_waits_for_mandatory_steam_confirmation(self):
        client=self.client()
        client.games[(42,1)]={'debug':client.debug,'window':('kwin-dbus',{'id':'console'})}
        with patch.object(bridge.cdp,'evaluate',return_value={'ok':False,'code':'steam_required'}),patch.object(bridge,'restore_console_window') as restore:
            self.assertEqual(client.execute({'op':'game_return','appid':42,'attempt':1})['code'],'steam_required')
            restore.assert_not_called()
            self.assertIn((42,1),client.games)

    def test_consumed_install_returns_focus_only_after_safe_completion_in_pinned_context(self):
        client = self.client()
        client.lock = threading.Lock()
        client.sessions['ticket'] = {'debug': client.debug, 'window': ('/unused/xdotool', '42'), 'focus_done': True}
        responses = [
            {'ok': True, 'appid': 382240, 'status': 'steam_required'},
            {'ok': False, 'appid': 382240, 'code': 'steam_required', 'detail': {'state': 8}},
            {'ok': True, 'appid': 382240, 'status': 'download_focus_safe'},
        ]
        with patch.object(client, 'call', side_effect=responses) as call, \
             patch.object(bridge, 'restore_console_window', return_value={'restored': True}) as focus, \
             patch.object(bridge.cdp, 'bindings', return_value=['127.0.0.1:8080']), \
             patch.object(bridge.cdp, 'assert_loopback'):
            result = client.execute({'op': 'confirm', 'appid': 382240, 'account': 'public-id', 'ticket': 'ticket', 'folder': 0})
            self.assertEqual(result['status'], 'steam_required')
            focus.assert_not_called()
            self.assertIn('ticket', client.sessions)
            client.update('another-context')
            focus.assert_called_once_with(('/unused/xdotool', '42'))
            self.assertNotIn('ticket', client.sessions)
            client.update('another-context')
            self.assertEqual(call.call_count, 3)
            self.assertEqual([item.args[1]['op'] for item in call.call_args_list], ['confirm', 'download_focus_check', 'download_focus_check'])
            self.assertTrue(all(item.args[0] == 'verified-shared-context' for item in call.call_args_list))

    def test_eula_cancel_stops_focus_watch_before_native_call_and_restores_only_after_decline(self):
        client=self.client()
        client.sessions['ticket']={'debug':client.debug,'window':('/unused/xdotool','42'),'download_watch':{},'download_deadline':99999999}
        def cancel(debug,request):
            self.assertNotIn('ticket',client.sessions)
            self.assertEqual(request['op'],'cancel')
            return {'ok':True,'appid':48190,'status':'cancelled','wizard_cancelled':True}
        with patch.object(client,'call',side_effect=cancel),patch.object(bridge,'restore_console_window',return_value={'restored':True}) as focus:
            result=client.execute({'op':'cancel','appid':48190,'ticket':'ticket','account':'public-id'})
        self.assertEqual(result['status'],'cancelled')
        focus.assert_called_once_with(('/unused/xdotool','42'))

    def test_cancellation_before_uri_readiness_closes_late_wizard_without_confirmation(self):
        client=self.client();client.lock=threading.Lock()
        client.sessions['ticket']={'debug':client.debug,'window':('/unused/xdotool','42'),'download_watch':{}}
        with patch.object(client,'call',side_effect=[{'ok':True,'appid':42,'status':'cancelling'},{'ok':True,'appid':42,'status':'cancelled','wizard_cancelled':True}]) as call, \
             patch.object(bridge,'restore_console_window',return_value={'restored':True}) as focus, \
             patch.object(bridge.cdp,'bindings',return_value=['127.0.0.1:8080']),patch.object(bridge.cdp,'assert_loopback'):
            self.assertEqual(client.execute({'op':'cancel','appid':42,'ticket':'ticket','account':'public-id'})['status'],'cancelling')
            self.assertNotIn('download_watch',client.sessions['ticket'])
            focus.assert_not_called()
            client.update('another-context')
            focus.assert_called_once()
            self.assertNotIn('ticket',client.sessions)
            self.assertEqual([item.args[1]['op'] for item in call.call_args_list],['cancel','cancel'])
