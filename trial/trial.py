import sys
def sub(p,a,b):
    s=open(p,encoding='utf8').read(); assert s.count(a)==1,(p,a,s.count(a)); open(p,'w',encoding='utf8',newline='\n').write(s.replace(a,b))
sub('core/src/update.rs','https://api.github.com/repos/PubCyBerry/Verbatim/releases/latest','http://10.0.2.2:8765/latest.json')
sub('app/src/update.rs','const FILES: &str = "https://github.com/PubCyBerry/Verbatim/releases/download/";','const FILES: &str = "http://10.0.2.2:8765/";')
sub('app/android/AndroidManifest.xml','        android:allowBackup="false"\n','        android:allowBackup="false"\n        android:usesCleartextTraffic="true"\n')
open('version.txt','w',newline='\n').write(sys.argv[1]+'\n')
