import sys
def sub(p,a,b):
    s=open(p,encoding='utf8').read(); assert s.count(a)==1,(p,a,s.count(a)); open(p,'w',encoding='utf8',newline='\n').write(s.replace(a,b))
sub('app/src/update.rs','Duration::from_secs(180)','Duration::from_secs(20)')
p='app/src/platform/android/update.rs'
if sys.argv[1]=='stuck': sub(p,'        env.call_method(&session, "commit", "(Landroid/content/IntentSender;)V", &[(&sender).into()])?;\n','        _ = &sender;\n')
if sys.argv[1]=='asks': sub(p,'const WITHOUT_ASKING: i32 = 2;','const WITHOUT_ASKING: i32 = 1;')
if sys.argv[1]=='busy': sub('app/src/controller/update.rs','        self.busy() || self.is_taken()','        true || self.busy() || self.is_taken()')
