from pathlib import Path
from PIL import Image
import re, subprocess as sp, time, xml.etree.ElementTree as ET

def cmd(*args, timeout=60):
    try:
        p=sp.run(args, text=True, errors="replace", capture_output=True, timeout=timeout)
        return p.returncode == 0,p.stdout
    except sp.TimeoutExpired:
        print("TIMEOUT", args[0:2])
        return False,""

def ui(action, *args, timeout=35):
    return cmd('apklayer','ui',action,pkg,*args,timeout=timeout)

def screen():
    out='/tmp/ui.xml'
    ok,_=ui('dump','-o',out)
    if not ok: return []
    try: tree=ET.parse(out)
    except Exception: return []
    labels=[(a.get('text') or a.get('content-desc') or '')[:80] for a in (n.attrib for n in tree.iter())]
    labels=[x for x in labels if x and len(x)<75 and '@' not in x and not re.search(r'[a-zA-Z0-9]{25}',x)]
    print('VISIBLE',pkg,labels[:24])
    return labels

def tap(label):
    for selector in ('text=', 'desc='):
        if ui('tap', selector+label)[0]:
            print('TAP',pkg,label)
            time.sleep(6)
            return True
    return False

def rendered(target):
    shot=str(Path.home()/'finn-evidence'/(pkg+'-'+target+'-app.png'))
    Path(shot).parent.mkdir(exist_ok=True)
    Path(shot).unlink(missing_ok=True)
    ok,_=cmd('apklayer','screenshot',target,shot)
    if not ok: return False
    with Image.open(shot) as im:
        g=im.convert('L')
        colors=len(set(g.resize((150,200)).getdata()))
        print('SCREENSHOT',target,im.size,colors,'gray levels')
        return colors>6

def window(target,seconds):
    deadline=time.monotonic()+seconds
    while time.monotonic()<deadline:
        for line in Path('/run/finn/state/windows.tsv').read_text().splitlines():
            f=line.split(chr(9))
            if len(f)>=7 and f[1] in [target,'apklayer-'+target] and int(f[5])>0 and int(f[6])>0:
                print('MAPPED',target,f[0],f[5:7])
                time.sleep(8)
                captured,_=cmd('/opt/apklayer-capture',pkg+'-'+target+'-desktop',timeout=18)
                print('DESKTOP_CAPTURE',pkg,target,captured)
                print('RENDER',target,rendered(target))
                return True
        time.sleep(3)
    print('NO_WINDOW',target)
    return False

def probe():
    apk=next(Path('/opt/clients').glob(pkg+'_*.apk'))
    ok,_=cmd('apklayer','install',str(apk),timeout=780)
    print('INSTALL',pkg,ok)
    if not ok: return
    time.sleep(3)
    ok,_=cmd('finn-session','--launch','android:'+pkg)
    print('LAUNCH',pkg,ok)
    if not ok or not window(pkg,260): return
    ui('wait','timeout=55000',timeout=65)
    labels=screen()
    if pkg.startswith('org.localsend'):
        time.sleep(20)
        print('LOCAL_SEND_FRAME',rendered(pkg))
        return
    if pkg=='com.aurora.store':
        for _ in range(5):
            if 'Anonymous' in labels:
                if tap('Anonymous'): time.sleep(45)
                break
            if 'Next' in labels: tap('Next')
            elif 'Finish' in labels: tap('Finish')
            else: break
            labels=screen()
    else:
        for label in ['Get started','Next','Skip','Finish']:
            if label in labels and tap(label): labels=screen()
        time.sleep(80)
    labels=screen()
    print('CATALOG_FRAME',pkg,rendered(pkg))
    print('CATALOG_DESKTOP',pkg,cmd('/opt/apklayer-capture',pkg+'-catalog',timeout=18)[0])
    if not any(tap(label) for label in ['Search','Search apps','Search for apps','Search Apps']):
        print('NO_SEARCH_CONTROL',pkg)
        return
    ui('text','Fossify Calculator')
    ui('key','ENTER')
    time.sleep(28)
    labels=screen()
    if not any(tap(t) for t in ['Fossify Calculator','Fossify Calculator Beta'] if t in labels):
        print('NO_TARGET_RESULT',pkg)
        return
    labels=screen()
    if not any(t.startswith('Fossify Calculator') for t in labels) or 'Install' not in labels:
        print('NO_CONFIRMED_INSTALL_CONTROL',pkg)
        return
    if cmd('apklayer','info','org.fossify.math')[0]:
        print('PREEXISTING_CHILD',pkg)
        return
    if not tap('Install'): return
    time.sleep(50)
    screen()
    target='org.fossify.math'
    if cmd('apklayer','info',target)[0] and cmd('finn-session','--launch','android:'+target)[0]:
        print('STORE_CHILD',pkg,window(target,180))
        cmd('apklayer','stop',target)
        print('REMOVE_CHILD',pkg,cmd('apklayer','uninstall',target)[0])
    else: print('NO_INSTALLED_CHILD',pkg)

for pkg in ['org.fdroid.fdroid','com.aurora.store','org.localsend.localsend_app']:
    try: probe()
    except Exception as e: print('PROBE_ERROR',pkg,type(e).__name__)
    finally: cmd('apklayer','stop',pkg)
