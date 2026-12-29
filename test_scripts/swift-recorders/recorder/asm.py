import re
p='/Volumes/My Shared Files/aiwork/tools/Untype-2/crates/untype-mac/src/meeting_recorder.rs'
s=open('inner.rs').read()
old=s[s.index("        self.on_main(|this| {\n            let cancelled"):s.index("    #[allow(clippy::type_complexity)]\n    fn begin(\n        self: &Arc<Self>,\n        options: &Meeting")]
new='''        let (listening_since, cancelled) = self
            .on_main(|this| {
                let cancelled = Arc::new(AtomicBool::new(false));
                let mut state = lock(&this.state);
                state.is_listening = true;
                state.timeout = Some(cancelled.clone());
                ((this.environment.uptime)(), cancelled)
            })
            .await;
        let this = Arc::downgrade(self);
        let sleep = self.environment.sleep.clone();
        tokio::spawn(async move {
            loop {
                sleep(0.25).await;
                if cancelled.load(Ordering::SeqCst) {
                    return;
                }
                let Some(this) = this.upgrade() else {
                    return;
                };
                let over = this
                    .on_main(move |this| {
                        let now = (this.environment.uptime)();
                        let last_speech = lock(&this.state).last_speech;
                        last_speech.is_some_and(|heard| now - heard >= Self::PAUSE) || now - listening_since >= 60.0
                    })
                    .await;
                if over {
                    this.finish().await;
                    return;
                }
            }
        });
        Ok(())
    }

'''
s=s.replace(old,new)
open('inner.rs','w').write(s)
body=''.join(('    '+l if l.strip() else l) for l in s.splitlines(True))
head=open(p).read()
if 'mod recording' in head: head=head[:head.index('\n#[cfg(feature = "recorder")]')]+'' 
head=head.replace('''//! PORT-NOTE: partial, rest of the file is ported later. Here is only the
//! error type `meeting_audio` throws.
''','''//! The error type is compiled with the feature `audio` (`meeting_audio`
//! throws it); everything else is in `recording`, with the feature
//! `recorder`, and re-exported here.
''')
open(p,'w').write(head.rstrip('\n')+'\n\n#[cfg(feature = "recorder")]\npub use recording::*;\n\n#[cfg(feature = "recorder")]\nmod recording {\n'+body+'}\n')
