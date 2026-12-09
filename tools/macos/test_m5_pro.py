"""Tests that do not need Wine, game assets, or network access."""
import importlib.util
import contextlib
import io
import os
from pathlib import Path
import tempfile
import unittest
from unittest import mock

spec = importlib.util.spec_from_file_location("m5_pro", Path(__file__).with_name("m5-pro.py"))
m5 = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m5)


class ProfileTests(unittest.TestCase):
    def test_measure_real_frames_without_full_pipeline_residency(self):
        for preset in m5.PRESETS:
            with self.subTest(preset=preset):
                values = m5.settings(preset)
                self.assertEqual(values["LARP_FRAME_GENERATION"], "off")
                self.assertEqual(values["LARP_KEEP_GRAPHICS_PIPELINES"], "0")
                self.assertEqual(values["LARP_TEXTURE_DETAIL"], "full")
                self.assertEqual(values["LARP_UPSCALER"], "dlss")

    def test_only_performance_profile_approximates_lighting(self):
        for preset in m5.PRESETS:
            values = m5.settings(preset)
            expected = "0" if preset == "performance" else "1"
            self.assertEqual(values["D3DM_SUPPORT_DXR"], expected)
            self.assertNotEqual(values["D3DM_SUPPORT_DXR"], values["LARP_ALLOW_NO_RT"])

    def test_saved_ray_choice_wins_and_keeps_menu_editable(self):
        with tempfile.TemporaryDirectory() as tmp:
            state = Path(tmp)
            menu = state / 'data/title/menu_style.ini'
            menu.parent.mkdir(parents=True)
            menu.write_text('display_mode = borderless\nmac_ray_tracing = 0\n')
            values = m5.ray_settings(m5.settings('balanced'), {}, state)
            self.assertEqual(values['D3DM_SUPPORT_DXR'], '0')
            self.assertEqual(values['LARP_ALLOW_NO_RT'], '1')
            self.assertIn('D3DM_SUPPORT_DXR', values['LARP_SET_BY_LAUNCHER'].split())
            self.assertEqual(menu.read_text(), 'display_mode = borderless\nmac_ray_tracing = 0\n')

    def test_explicit_ray_choice_wins_and_is_not_marked_menu_editable(self):
        with tempfile.TemporaryDirectory() as tmp:
            state = Path(tmp)
            menu = state / 'data/title/menu_style.ini'
            menu.parent.mkdir(parents=True)
            menu.write_text('mac_ray_tracing = 0\n')
            env = {'D3DM_SUPPORT_DXR': '1', 'LARP_SET_BY_LAUNCHER': 'D3DM_SUPPORT_DXR LARP_RT_MISS'}
            selected = {**m5.settings('performance'), 'D3DM_SUPPORT_DXR': '1'}
            values = m5.ray_settings(selected, env, state)
            self.assertEqual(values['D3DM_SUPPORT_DXR'], '1')
            self.assertEqual(values['LARP_ALLOW_NO_RT'], '0')
            self.assertEqual(values['LARP_SET_BY_LAUNCHER'], 'LARP_RT_MISS')

    def test_ambiguous_title_preferences_do_not_change_profile(self):
        with tempfile.TemporaryDirectory() as tmp:
            state = Path(tmp)
            for title in ('a', 'b'):
                menu = state / 'data' / title / 'menu_style.ini'
                menu.parent.mkdir(parents=True)
                menu.write_text('mac_ray_tracing = 0\n')
            values = m5.ray_settings(m5.settings('balanced'), {}, state)
            self.assertEqual(values['D3DM_SUPPORT_DXR'], '1')

    def test_invalid_ray_override_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaisesRegex(ValueError, 'must be 0 or 1'):
                m5.ray_settings({'D3DM_SUPPORT_DXR': 'false'}, {'D3DM_SUPPORT_DXR': 'false'}, Path(tmp))

    def test_missing_explicit_wine_does_not_silently_use_another(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            fallback = root / "target/wine-cx/bin/wine"
            fallback.parent.mkdir(parents=True)
            fallback.write_text("#!/bin/sh\n")
            fallback.chmod(0o755)
            self.assertEqual(m5.find_wine(root, root / "state", root / "home"), fallback.resolve())
            with self.assertRaises(ValueError):
                m5.find_wine(root, root / "state", root / "home", root / "missing")

    def test_launcher_preserves_arguments_and_uses_installed_state(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp).resolve()
            root, state, wine_root = base / 'source', base / 'state', base / 'wine'
            (root / 'target').mkdir(parents=True)
            (root / 'target/wineprefix-play').symlink_to(state / 'wineprefix')
            wine = wine_root / 'bin/wine'
            wine.parent.mkdir(parents=True)
            wine.write_text('#!/bin/sh\n')
            wine.chmod(0o755)
            (wine_root / 'lib/external/D3DMetal.framework').mkdir(parents=True)
            core = wine_root / 'lib/wine/x86_64-windows/nvngx-on-metalfx.dll'
            core.parent.mkdir(parents=True)
            core.touch()
            forwarded = ['run', '--execute', '/path with spaces/game.exe', '--console', 'series-s']
            with mock.patch.object(m5, '__file__', str(root / 'tools/macos/m5-pro.py')), \
                 mock.patch.object(m5.sys, 'argv', ['m5-pro.py', '--launcher-args', *forwarded]), \
                 mock.patch.dict(os.environ, {'WINE': str(wine), 'LARP_DATA_DIR': 'another-runner', 'LARP_RESOLUTION': '1664x936'}, clear=True), \
                 mock.patch.object(m5.subprocess, 'run', return_value=mock.Mock(returncode=0)) as signed, \
                 mock.patch.object(m5.os, 'execve') as execute, contextlib.redirect_stdout(io.StringIO()):
                m5.main()
            _, command, environment = execute.call_args.args
            self.assertEqual(command[2:], forwarded)
            self.assertEqual(environment['WINEPREFIX'], str(state / 'wineprefix'))
            self.assertEqual(environment['LARP_RESOLUTION'], '1664x936')
            self.assertNotIn('LARP_DATA_DIR', environment)
            signed.assert_called_once_with(['/usr/bin/codesign', '--verify', str(wine_root / 'lib/wine/x86_64-unix/wine')], capture_output=True)
            self.assertEqual(environment['D3DM_SUPPORT_DXR'], '1')

    def test_launcher_rejects_incompatible_benchmark_before_starting(self):
        with mock.patch.object(m5.sys, 'argv', ['m5-pro.py', '--launcher-args', 'run', '--execute', '/a.exe']), \
             mock.patch.dict(os.environ, {'VICTORY_BENCH_OUT': '/tmp/result.json'}, clear=True), \
             mock.patch.object(m5.os, 'execve') as execute:
            with self.assertRaisesRegex(ValueError, 'benchmark is not supported'):
                m5.main()
            execute.assert_not_called()

    def test_state_inside_source_is_rejected_before_starting(self):
        root = Path(m5.__file__).resolve().parents[2]
        with mock.patch.object(m5.sys, 'argv', ['m5-pro.py', '--state-dir', str(root / 'target/state'), '--launcher-args', 'run']), \
             mock.patch.object(m5.os, 'execve') as execute:
            with self.assertRaisesRegex(ValueError, 'outside the source tree'):
                m5.main()
            execute.assert_not_called()

    def test_standalone_console_selection_reaches_runner(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            title = root / 'title with spaces.exe'
            title.touch()
            wine = root / 'wine/bin/wine'
            (root / 'wine/lib/external/D3DMetal.framework').mkdir(parents=True)
            core = root / 'wine/lib/wine/x86_64-windows/nvngx-on-metalfx.dll'
            core.parent.mkdir(parents=True)
            core.touch()
            for console in ('series-s', 'series-x'):
                with self.subTest(console=console), \
                     mock.patch.object(m5.sys, 'argv', ['m5-pro.py', str(title), '--state-dir', str(root / 'state'), '--preset', 'rt-performance', '--console', console]), \
                     mock.patch.dict(os.environ, {}, clear=True), \
                     mock.patch.object(m5, 'find_wine', return_value=wine), \
                     mock.patch.object(m5.subprocess, 'run', return_value=mock.Mock(returncode=0)), \
                     mock.patch.object(m5.os, 'execve') as execute, contextlib.redirect_stdout(io.StringIO()):
                    m5.main()
                _, command, env = execute.call_args.args
                self.assertEqual(command[2:], ['run', str(title.resolve()), '--execute', '--console', console])
                self.assertEqual(env['D3DM_SUPPORT_DXR'], '1')
                self.assertEqual(env['LARP_RESOLUTION'], '1664x936')
                self.assertEqual(env['LARP_UPSCALER_SCALE'], 'balanced')

    def test_conflicting_console_sources_fail_before_start(self):
        with mock.patch.object(m5.sys, 'argv', ['m5-pro.py', '--console', 'series-x', '--launcher-args', 'run', '--console', 'series-s']), \
             mock.patch.object(m5.os, 'execve') as execute:
            with self.assertRaisesRegex(ValueError, 'Select Series X/S in Americas Launcher'):
                m5.main()
            execute.assert_not_called()


if __name__ == "__main__":
    unittest.main()
