using System;
using System.Drawing;
using System.Speech.Recognition;
using System.Windows.Forms;
using System.Linq;
using System.Runtime.InteropServices;

namespace DesktopCanvas {
    // Only a physical hold while this form has focus starts the local recognizer.
    // Release produces an editable draft. No automatic send and no audio files.
    sealed class Talk:IDisposable {
        SpeechRecognitionEngine engine;
        readonly Action<string> note,append;
        readonly Timer guard=new Timer{Interval=250};
        long limit;
        internal bool Active{get{return engine!=null;}}
        internal bool Finishing{get;private set;}
        internal static SpeechRecognitionEngine Make(){
            var zh=SpeechRecognitionEngine.InstalledRecognizers().FirstOrDefault(x=>x.Culture.Name=="zh-CN");
            if(zh==null)throw new InvalidOperationException();
            var e=new SpeechRecognitionEngine(zh);
            try{e.LoadGrammar(new DictationGrammar());return e;}catch{e.Dispose();throw;}
        }
        internal Talk(Action<string> info,Action<string> add){
            note=info;append=add;
            guard.Tick+=(s,e)=>{if(V.Now<limit)return;if(Finishing)Reset("听写已结束");else Stop();};
        }
        bool got;
        internal void Start(){
            if(Active)return;
            try{
                got=false;engine=Make();
                engine.SpeechRecognized+=(s,e)=>{
                    if(s==engine && e.Result!=null && !string.IsNullOrWhiteSpace(e.Result.Text)){
                        got=true;append(e.Result.Text);
                    }
                };
                engine.RecognizeCompleted+=(s,e)=>{if(s==engine)Reset(got?"核对文字，回车发送":"没听清，可以再说一遍");};
                engine.SetInputToDefaultAudioDevice();
                engine.RecognizeAsync(RecognizeMode.Multiple);
                limit=V.Now+25000;guard.Start();note("正在听写，松开结束");
            }catch{Reset("中文听写不可用，请用键盘");}
        }
        internal void Stop(){
            if(!Active||Finishing)return;
            try{Finishing=true;limit=V.Now+1800;note("正在整理文字…");engine.RecognizeAsyncStop();}
            catch{Reset("听写已停止");}
        }
        void Reset(string status){
            guard.Stop();var old=engine;engine=null;Finishing=false;
            if(old!=null){try{old.RecognizeAsyncCancel();}catch{}try{old.Dispose();}catch{}}
            if(status!=null)note(status);
        }
        public void Dispose(){Reset(null);guard.Dispose();}
    }
}

