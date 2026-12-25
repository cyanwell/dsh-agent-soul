using System;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Windows.Forms;
[assembly:AssemblyTitle("Desktop Canvas")]
[assembly:AssemblyProduct("Desktop Canvas for AgentSoul")]
[assembly:AssemblyVersion("3.7.0.0")]

static class Start {
    static string Interpreter(string root){
        string custom=Environment.GetEnvironmentVariable("CANVAS_PYTHONW");
        if(!String.IsNullOrEmpty(custom)&&Path.IsPathRooted(custom)&&File.Exists(custom))return custom;
        string local=Path.Combine(root,".venv","Scripts","pythonw.exe");
        if(File.Exists(local))return local;
        foreach(string raw in (Environment.GetEnvironmentVariable("PATH")??"").Split(';')){
            string folder=raw.Trim(' ','"');
            if(folder.Length==0||!Path.IsPathRooted(folder)||folder.EndsWith("WindowsApps",StringComparison.OrdinalIgnoreCase))continue;
            string file=Path.Combine(folder,"pythonw.exe");
            if(File.Exists(file))return file;
        }
        throw new InvalidOperationException("找不到 Python。请在本目录按 README 安装依赖，或设置 CANVAS_PYTHONW。");
    }
    [STAThread] static int Main(string[] args){
        try{
            string root=AppDomain.CurrentDomain.BaseDirectory,dir=Path.Combine(root,"app");
            string host=Array.IndexOf(args,"--practice")>=0?"practice":Array.IndexOf(args,"--bridge")>=0?"bridge":"agentsoul";
            string file=Path.Combine(dir,"dialogue.py");
            if(!File.Exists(file)||!File.Exists(Path.Combine(dir,"CanvasStage.exe"))||!File.Exists(Path.Combine(dir,"CanvasComposer.exe")))
                throw new Exception("请先完整解压 Desktop Canvas。缺少 app 文件夹或程序。");
            bool manage=Array.IndexOf(args,"--manage")>=0;
            if(manage)file=Path.Combine(dir,"soul_pair.py");
            string param=manage?"":" "+host+(Array.IndexOf(args,"--tray")>=0?" --tray":"");
            string py=Interpreter(root);
            var info=new ProcessStartInfo(manage?Path.Combine(Path.GetDirectoryName(py),"python.exe"):py,
                "-I -B -X utf8 \""+file+"\""+param){
                UseShellExecute=false,WorkingDirectory=dir,CreateNoWindow=!manage,
                WindowStyle=manage?ProcessWindowStyle.Normal:ProcessWindowStyle.Hidden
            };
            using(var process=Process.Start(info)){
                if(process==null)throw new Exception("启动失败。请检查运行环境。");
                if(manage){process.WaitForExit();return process.ExitCode;}
                if(process.WaitForExit(1500)&&process.ExitCode!=0)
                    throw new Exception("启动失败，请运行 check.cmd 检查 Python 依赖与原生程序。");
            }
            return 0;
        }catch(Exception e){
            MessageBox.Show(e.Message,"Desktop Canvas",MessageBoxButtons.OK,MessageBoxIcon.Warning);
            return 1;
        }
    }
}
