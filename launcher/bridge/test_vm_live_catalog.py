import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch, call
import vm_live_catalog as live
import temporary_cdp_probe as cdp


class CatalogTests(unittest.TestCase):
    def test_asset_allowlist_does_not_read_arbitrary_urls_or_credentials(self):
        self.assertTrue(live.safe_asset('https://steamloopback.host/images/apps/42/hash_library_600x900.jpg', 42))
        self.assertTrue(live.safe_asset('https://cdn.akamai.steamstatic.com/steam/apps/42/library_600x900.jpg', 42))
        self.assertTrue(live.safe_asset('https://steamloopback.host/appcache/librarycache/42_library_600x900.jpg', 42))
        for url in ('file:///secret', 'https://evil.example/steam/apps/42/image.jpg',
                    'https://steamloopback.host/auth/42', 'https://steamloopback.host/images/apps/42/x?token=secret',
                    'https://user:password@steamloopback.host/images/apps/42/x'):
            self.assertFalse(live.safe_asset(url, 42))

    def test_publish_is_private_fresh_account_scoped_and_excludes_remote_urls(self):
        root = Path(__file__).resolve().parents[1] / '.checks'
        root.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=root) as directory:
            path = Path(directory) / 'catalog.json'
            data = {'source': 'steam-ui-vm-dev', 'initialized': True, 'account_id': '76561198000000000',
                    'games': [{'appid': 42, 'name': 'Actual title', 'app_type': 1, 'cover': 'https://steamloopback.host/images/apps/42/a.jpg'}]}
            live.publish(path, data, {(data['account_id'], 42): 'jpg'}, live.time.time() + 100)
            result = json.loads(path.read_text())
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)
            self.assertEqual(result['games'][0]['cover_ext'], 'jpg')
            self.assertNotIn('cover', result['games'][0])
            self.assertLessEqual(result['expires_at'] - result['observed_at'], 15)
            data['downloads']={'available':True,'observed_at':123,'revision':2,'items':[{'appid':42,'active':True,'downloaded_bytes':250,'total_bytes':1000}], 'trace': {'private_extra':'not exported'}}
            live.publish(path, data, {}, live.time.time()+100)
            exported=json.loads(path.read_text())['downloads']
            self.assertEqual(exported['items'][0]['downloaded_bytes'],250)
            self.assertEqual(exported['revision'],2)
            self.assertNotIn('trace',exported)
            data['account_id'] = '76561198000000001'
            live.publish(path, data, {('76561198000000000', 42): 'jpg'}, live.time.time() + 100)
            self.assertIsNone(json.loads(path.read_text())['games'][0]['cover_ext'])

    def test_exception_still_closes_debug_client_and_restarts_without_cdp(self):
        with patch.object(cdp.Path, 'read_text', return_value='ID=bazzite'), \
             patch.object(cdp.Path, 'exists', return_value=False), \
             patch.object(cdp, 'command', return_value=type('Result', (), {'stdout': 'kvm'})()), \
             patch.object(cdp.shutil, 'which', side_effect=lambda name: '/usr/bin/' + name), \
             patch.object(cdp, 'bindings', return_value=[]), \
             patch.object(cdp, 'client_pids', return_value=[123]), \
             patch.object(cdp, 'stop_client') as stop, patch.object(cdp, 'launch') as launch, \
             patch.object(cdp.signal, 'signal'), patch.object(cdp.signal, 'alarm'), \
             patch.object(cdp.time, 'sleep'):
            with self.assertRaisesRegex(RuntimeError, 'fixture failure'):
                with cdp.temporary_session(10):
                    raise RuntimeError('fixture failure')
            self.assertEqual(stop.call_args_list, [call(), call(force=True)])
            self.assertEqual(launch.call_args_list[-1], call([]))
            self.assertIn('127.0.0.1', launch.call_args_list[0].args[0])


if __name__ == '__main__':
    unittest.main()
