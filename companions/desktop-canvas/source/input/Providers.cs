using System;
using System.Linq;
namespace DesktopCanvas {
    sealed partial class Composer {
        internal static readonly string[] ProvidersAvailable={"agentsoul","practice","bridge"};
        internal static bool Supports(string name){return ProvidersAvailable.Contains(name);}
        bool Native{get{return host=="agentsoul";}}
        bool HasList{get{return Native;}}
        static string ProviderTitle(string name){
            switch(name){
                case "agentsoul":return "AgentSoul   ·   本机配对会话";
                case "practice":return "本机试写   ·   画笺与长文排版";
                default:return "外接宿主   ·   本机开发接口";
            }
        }
        string DraftHint(){return host=="practice"?"输入 /画笺 青岚，或直接粘贴长文":Native?"输入文字或拖入文档资料":"写些文字，也可拖入文件或图片";}
        string Detail(){
            if(host=="practice")return "本机演示。输入 /画笺 试试配图，截屏只在本机用于布局。";
            if(host=="bridge")return "开启后，本机外接宿主可领取用户输入、附件和本轮桌面截图。";
            if(!active)return "开启后用 Ctrl+L 选择会话。桌面截图只在本机用于布局。";
            return thread.Length==0?"按 Ctrl+L 选择 AgentSoul 会话。":"发送文字和文档资料给 AgentSoul。桌面截图留在本机。";
        }
    }
}
