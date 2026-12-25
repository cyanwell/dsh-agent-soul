using System;
using System.Collections.Generic;
using System.Drawing;
using System.Linq;
using System.Threading;
using Map=System.Collections.Generic.Dictionary<string,object>;

namespace DesktopCanvas {
    // A page owns its observations. Only the UI thread ever touches Layer or HWND state.
    // The MTA reader can stall in a provider without holding the paint or input thread.
    sealed class Motion {
        sealed class Link {
            internal long Serial;
            internal Track Target;
        }
        sealed class Page {
            internal volatile Track[] Active=new Track[0];
            internal volatile bool Stop;
            internal void Run(){
                try{
                    long check=0;
                    while(!Stop){
                        long now=V.Now;
                        if(now>=check){
                            if(!Win.Normal())break;
                            check=now+230;
                        }
                        bool quick=false,working=false;
                        foreach(var point in Active){
                            if(Stop)break;
                            if(point.Done)continue;
                            working=true;
                            point.Tick();
                            quick|=point.Fast;
                        }
                        if(!working)Thread.Sleep(190);
                        else if(!quick)Thread.Sleep(18);
                        else if(V.Now-now<9)Thread.Sleep(5);
                        else Thread.Yield();
                    }
                }finally{foreach(var point in Active)point.Release();}
            }
        }
        readonly Dictionary<string,Link> links=new Dictionary<string,Link>();
        readonly Dictionary<Point,Track> ready=new Dictionary<Point,Track>();
        Page reader;
        bool reported;
        internal string Mode="system";
        internal bool Active{get{return links.Count>0;}}
#if FIXTURE_KEY
        internal object Metrics(){return links.ToDictionary(i=>i.Key,i=>i.Value.Target.Stats());}
#endif
        internal void Configure(string mode,Dictionary<string,Layer> items){
            if(mode==Mode)return;
            // On an explicit mode change keep the last painted coordinates, but
            // revoke the old reader immediately. Never bind to what replaced a target.
            Freeze(items);Mode=mode;
        }
        internal void Freeze(Dictionary<string,Layer> items){
            foreach(var pair in links){
                Layer item;
                if(items.TryGetValue(pair.Key,out item)&&item.Serial==pair.Value.Serial)
                    item.Place(item.Travel,item.Viewport,"fixed");
            }
            Clear();
        }
        internal void Clear(){
            if(reader!=null){reader.Stop=true;foreach(var t in reader.Active)t.Retired=true;reader=null;}
            links.Clear();ready.Clear();reported=false;
        }
        internal void Drop(string id){
            Link link;
            if(!links.TryGetValue(id,out link))return;
            links.Remove(id);
            if(!links.Values.Any(l=>l.Target==link.Target))link.Target.Retired=true;
            if(links.Count==0){Clear();return;}
            reader.Active=links.Values.Select(i=>i.Target).Distinct().ToArray();
        }
        static Point XY(object[] xy){
            return new Point((int)V.Num(xy[0],-200000,200000),(int)V.Num(xy[1],-200000,200000));
        }
        internal object Prepare(Engine owner,Map p){
            p.Known("n op epoch points display");
            ready.Clear();
            var screen=owner.Displays[p.I("display",0,0,owner.Displays.Length-1)].Bounds;
            var seen=new HashSet<Point>(links.Values.Select(l=>l.Target.Origin));
            var fresh=new List<Point>();
            foreach(var raw in p.List("points",1,16)){
                var at=XY(V.Array(raw,2,2));
                V.Need(screen.Contains(at),"target outside display");
                if(seen.Add(at))fresh.Add(at);
            }
            V.Need(seen.Count<=16,"at most 16 distinct page targets");
            if(Mode!="fixed")foreach(var at in fresh){
                var t=new Track(at,screen,Mode=="local");
                t.Prepare();
                ready[at]=t;
            }
            return new{mode=Mode};
        }
        internal object Attach(Engine owner,Map packet){
            packet.Known("n op epoch items");
            var pending=new Dictionary<string,Link>();
            var targets=links.Values.Select(i=>i.Target).Distinct().ToDictionary(t=>t.Origin);
            foreach(var raw in packet.List("items",1,56)){
                var p=V.Obj(raw);p.Known("id serial point");
                string id=p.Key("id");
                Layer layer;
                V.Need(owner.Items.TryGetValue(id,out layer)&&layer.Serial==p.I("serial",-1,1,16000000),"stale follow owner");
                V.Need(!links.ContainsKey(id)&&!pending.ContainsKey(id),"duplicate follow target");
                var pos=XY(p.List("point",2,2));
                V.Need(layer.Screen.Bounds.Contains(pos),"point outside observed display");
                Track t;
                if(!targets.TryGetValue(pos,out t)){
                    if(!ready.TryGetValue(pos,out t))t=new Track(pos,layer.Screen.Bounds,false);
                    targets.Add(pos,t);
                }
                pending[id]=new Link{Serial=layer.Serial,Target=t};
            }
            V.Need(targets.Count<=16,"at most 16 distinct page targets");
            ready.Clear();
            if(Mode=="fixed")return new{mode=Mode,targets=0};
            bool launch=reader==null;
            if(launch)reader=new Page();
            foreach(var pair in pending){
                links.Add(pair.Key,pair.Value);
                var layer=owner.Items[pair.Key];
                var pose=pair.Value.Target.Latest;
                layer.Place(pose.Delta,pose.Clip,pose.State);
            }
            reader.Active=targets.Values.ToArray();
            if(launch){
                var thread=new Thread(reader.Run){Name="Canvas viewport geometry",IsBackground=true};
                thread.SetApartmentState(ApartmentState.MTA);thread.Start();
            }
            return new{mode=Mode,targets=targets.Count};
        }
        internal void Present(Dictionary<string,Layer> items){
            foreach(var pair in links){
                Layer layer;
                if(!items.TryGetValue(pair.Key,out layer)||layer.Serial!=pair.Value.Serial)continue;
                var pose=pair.Value.Target.Latest;
                if(!reported&&layer.Owner.Dialogue&&(pose.State=="fixed"||pose.State=="window")){
                    reported=true;
                    layer.Owner.Signal(new{ev="follow_unavailable",epoch=layer.Owner.Epoch,mode=Mode});
                }
                if(V.Now-pose.Time>1500&&pose.State!="fixed"&&pose.State!="lost")
                    layer.Place(pose.Delta,Rectangle.Empty,"delayed");
                else layer.Place(pose.Delta,pose.Clip,pose.State);
            }
        }
    }
    sealed class Pose {
        internal readonly Point Delta;
        internal readonly Rectangle Clip;
        internal readonly string State;
        internal readonly long Time=V.Now;
        internal Pose(Point travel,Rectangle clip,string state){Delta=travel;Clip=clip;State=state;}
    }
}
