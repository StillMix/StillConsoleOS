import contextlib
import io
import json
import unittest
from unittest.mock import patch
import compare_install_contexts as probe


class ContextComparisonTests(unittest.TestCase):
    def test_shared_context_is_locked_before_cancellation_and_reused(self):
        appid = 382240
        target = {'id': 'shared', 'title': 'SharedJSContext', 'url': 'https://steamloopback.host/sharedjscontext',
                  'webSocketDebuggerUrl': 'ws://127.0.0.1:8080/devtools/page/test'}
        reads = 0
        clock = 0
        calls = []

        def evaluate(debug, expression):
            nonlocal reads
            self.assertEqual(debug, target['webSocketDebuggerUrl'])
            self.assertNotIn('.ContinueInstall(', expression)
            if '.OpenInstallWizard(' in expression:
                self.assertEqual(reads, 3)  # initial -> URI ready -> cancellation
                self.assertIn(f'[{appid}]', expression)
                calls.append('open')
                return True
            reads += 1
            state = (0, 7, 16)[reads - 1] if reads <= 3 else 7
            return {'ui': False, 'owned': True, 'logged_in': True, 'can_open': True,
                    'state': state, 'apps': [appid] if state == 7 else [], 'current': 0,
                    'required': 1000 if state == 7 else 0, 'error': 0}

        def monotonic():
            nonlocal clock
            clock += .1
            return clock

        output = io.StringIO()
        with patch.object(probe, 'targets', return_value=[target]), \
             patch.object(probe.cdp, 'temporary_session', return_value=contextlib.nullcontext()), \
             patch.object(probe.cdp, 'STEAM', '/unused/steam'), \
             patch.object(probe.cdp, 'evaluate', side_effect=evaluate), \
             patch.object(probe.subprocess, 'Popen') as uri, \
             patch.object(probe.time, 'monotonic', side_effect=monotonic), \
             patch.object(probe.time, 'sleep'), contextlib.redirect_stdout(output):
            probe.main(appid)
        uri.assert_called_once()
        self.assertIn(f'steam://install/{appid}', uri.call_args.args[0])
        records = [json.loads(line) for line in output.getvalue().splitlines() if line.startswith('{')]
        self.assertEqual(len([record for record in records if record.get('phase') == 'uri']), 1)
        self.assertEqual(next(record for record in records if 'locked_context' in record)['locked_context'][0], 'SharedJSContext')
        self.assertEqual(calls, ['open'])
        self.assertTrue(records[-1]['comparison']['ui_call_ready'])
        self.assertFalse(records[-1]['comparison']['ContinueInstall_called'])
