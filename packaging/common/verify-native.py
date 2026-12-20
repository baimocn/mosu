#!/usr/bin/env python3
"""Start the native GUI with a synthetic archive and retain startup evidence."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

parser=argparse.ArgumentParser()
parser.add_argument('gui',type=Path)
parser.add_argument('evidence',type=Path)
args=parser.parse_args()
args.evidence.mkdir(parents=True,exist_ok=True)
with tempfile.TemporaryDirectory(prefix='mosu-startup-') as temp:
    env=dict(os.environ,MOSU_HOME=temp,MOSU_DEMO='0',ICED_BACKEND='tiny-skia',MOSU_GUI_START_TAB='home')
    with (args.evidence/'startup.log').open('wb') as log:
        process=subprocess.Popen([str(args.gui.resolve())],env=env,stdout=log,stderr=log)
        try:
            for _ in range(60):
                time.sleep(0.1)
                if process.poll() is not None:
                    raise RuntimeError(f'Native GUI exited during startup with {process.returncode}')
            assert (Path(temp)/'ai.db').exists(),'GUI did not finish loading the sample workspace'
            (args.evidence/'startup.json').write_text(json.dumps({'status':'passed','duration_seconds':6,'archive':'synthetic','manual_ime_verified':False},indent=2)+'\n')
            print('Native GUI stayed running and loaded an isolated sample workspace')
        finally:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
