#!/usr/bin/python3
import gettext, json, locale, os, subprocess, threading
from pathlib import Path
import gi
gi.require_version("Gtk","4.0")
from gi.repository import Gtk, GLib

APP_ID="io.github.victory_manager"
def find_project():
    for p in [Path(os.getenv("VICTORY_PROJECT_DIR","/nonexistent")),Path.cwd(),Path.home()/"xmem-Nvidia"]:
        if (p/"run.sh").is_file(): return p.resolve()
    return Path.home()

class Manager(Gtk.Application):
    def __init__(self):
        super().__init__(application_id=APP_ID)
        self.project=find_project(); self.busy=False
        self.settings_path=Path.home()/".config/victory-manager/settings.json"
        try: self.language=json.loads(self.settings_path.read_text()).get("language","auto")
        except Exception: self.language="auto"
        self.set_language(self.language)
    def set_language(self, lang):
        if lang=="auto":
            try: lang="de" if (locale.getlocale()[0] or "").lower().startswith("de") else "en"
            except Exception: lang="en"
        self.trans=gettext.translation("victory-manager","/usr/share/locale",languages=[lang],fallback=True)
    def _(self,s): return self.trans.gettext(s)
    def config(self):
        out={}
        try:
            for line in (self.project/"run.conf").read_text().splitlines():
                if "=" in line and not line.lstrip().startswith("#"):
                    k,v=line.split("=",1); out[k.strip()]=v.strip().strip(chr(34) + chr(39))
        except OSError: pass
        return out
    def save_config(self,*_):
        self.project=Path(self.project_entry.get_text()).expanduser().resolve()
        if not (self.project/"run.sh").is_file(): self.log(self._("This folder does not contain run.sh.\n")); return
        updates={"GAME":self.game_entry.get_text().strip(),"VICTORY_UM_LOG":self.loglevel.get_active_id() or "1","VICTORY_UM_SUBMIT_LOG":"1" if self.telemetry.get_active() else "0"}
        path=self.project/"run.conf"
        try: lines=path.read_text().splitlines()
        except OSError: lines=["# Local run.sh settings."]
        seen=set(); result=[]
        for line in lines:
            key=line.split("=",1)[0].strip() if "=" in line and not line.lstrip().startswith("#") else None
            if key in updates: result.append(f"{key}={updates[key]}"); seen.add(key)
            else: result.append(line)
        result += [f"{k}={v}" for k,v in updates.items() if k not in seen]
        path.write_text("\n".join(result).rstrip()+"\n")
        self.status.set_text(self._("Settings saved"))
    def do_activate(self):
        self.win=Gtk.ApplicationWindow(application=self,title="VIctory Manager")
        self.win.set_default_size(720,650)
        root=Gtk.Box(orientation=Gtk.Orientation.VERTICAL,spacing=12)
        root.set_margin_top(18); root.set_margin_bottom(18); root.set_margin_start(20); root.set_margin_end(20)
        self.win.set_child(root)
        root.append(Gtk.Label(label=self._("Project folder"),xalign=0))
        row=Gtk.Box(spacing=8); self.project_entry=Gtk.Entry(); self.project_entry.set_hexpand(True); self.project_entry.set_text(str(self.project)); row.append(self.project_entry)
        b=Gtk.Button(label=self._("Choose…")); b.connect("clicked",self.pick,self.project_entry); row.append(b); root.append(row)
        row=Gtk.Box(spacing=8); row.append(Gtk.Label(label=self._("Game dump"),xalign=0)); self.game_entry=Gtk.Entry(); self.game_entry.set_hexpand(True); self.game_entry.set_placeholder_text("/path/to/game dump"); self.game_entry.set_text(self.config().get("GAME","")); row.append(self.game_entry)
        b=Gtk.Button(label=self._("Browse…")); b.connect("clicked",self.pick,self.game_entry); row.append(b); root.append(row)
        grid=Gtk.Grid(column_spacing=10,row_spacing=10); grid.set_column_homogeneous(True)
        self.buttons=[]
        for i,(mode,label) in enumerate([("play","Play"),("shaders","Prepare shaders"),("warm","Warm pipelines"),("doctor","System diagnostics")]):
            b=Gtk.Button(label=self._(label)); b.connect("clicked",self.run,mode); grid.attach(b,i%2,i//2,1,1); self.buttons.append(b)
        root.append(grid)
        frame=Gtk.Frame(label=self._("Settings")); settings=Gtk.Grid(column_spacing=12,row_spacing=8); settings.set_margin_top(10); settings.set_margin_bottom(10); settings.set_margin_start(12); settings.set_margin_end(12)
        settings.attach(Gtk.Label(label=self._("Language"),xalign=0),0,0,1,1)
        self.lang=Gtk.ComboBoxText()
        for k,v in [("auto",self._("System default")),("en","English"),("de","Deutsch")]: self.lang.append(k,v)
        self.lang.set_active_id(self.language); self.lang.connect("changed",self.change_language); settings.attach(self.lang,1,0,1,1)
        settings.attach(Gtk.Label(label=self._("UM log level"),xalign=0),0,1,1,1)
        self.loglevel=Gtk.ComboBoxText()
        for k,v in [("0",self._("Quiet")),("1",self._("Summary")),("2",self._("Detailed"))]: self.loglevel.append(k,v)
        self.loglevel.set_active_id(self.config().get("VICTORY_UM_LOG","1")); settings.attach(self.loglevel,1,1,1,1)
        self.telemetry=Gtk.CheckButton(label=self._("Queue telemetry")); self.telemetry.set_active(self.config().get("VICTORY_UM_SUBMIT_LOG","1")=="1"); settings.attach(self.telemetry,0,2,2,1)
        save=Gtk.Button(label=self._("Save settings")); save.connect("clicked",self.save_config); settings.attach(save,1,3,1,1); frame.set_child(settings); root.append(frame)
        self.status=Gtk.Label(label=self._("Ready"),xalign=0); root.append(self.status)
        self.output=Gtk.TextView(); self.output.set_editable(False); self.output.set_monospace(True)
        sc=Gtk.ScrolledWindow(); sc.set_vexpand(True); sc.set_child(self.output); root.append(sc)
        row=Gtk.Box(spacing=8); b=Gtk.Button(label=self._("Open last log")); b.connect("clicked",self.open_log); row.append(b)
        b=Gtk.Button(label=self._("Clear output")); b.connect("clicked",lambda *_:self.output.get_buffer().set_text("")); row.append(b); root.append(row)
        self.win.present()
    def pick(self,_button,entry):
        dlg=Gtk.FileChooserNative(title=self._("Choose folder"),transient_for=self.win,action=Gtk.FileChooserAction.SELECT_FOLDER,accept_label=self._("Select"),cancel_label=self._("Cancel"))
        dlg.connect("response",lambda d,r:entry.set_text(d.get_file().get_path()) if r==Gtk.ResponseType.ACCEPT and d.get_file() else None); dlg.show()
    def change_language(self,combo):
        self.language=combo.get_active_id() or "auto"; self.set_language(self.language)
        self.settings_path.parent.mkdir(parents=True,exist_ok=True); self.settings_path.write_text(json.dumps({"language":self.language}))
        self.log(self._("Language saved; restart the app to apply all labels.\n"))
    def log(self,s):
        buf=self.output.get_buffer(); buf.insert(buf.get_end_iter(),s)
    def run(self,_button,mode):
        if self.busy: return
        self.project=Path(self.project_entry.get_text()).expanduser().resolve()
        if not (self.project/"run.sh").is_file(): self.log(self._("Select the project folder containing run.sh.\n")); return
        if mode in ("play","shaders","warm"):
            if not self.game_entry.get_text().strip(): self.log(self._("Select your game dump folder first.\n")); return
            self.save_config()
        self.busy=True
        for b in self.buttons:b.set_sensitive(False)
        self.status.set_text(self._("Running…")); self.log(f"\n$ ./run.sh {mode}\n")
        threading.Thread(target=self.worker,args=(mode,),daemon=True).start()
    def worker(self,mode):
        code=-1
        try:
            p=subprocess.Popen(["bash","./run.sh",mode],cwd=self.project,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True,bufsize=1)
            for line in p.stdout: GLib.idle_add(self.log,line)
            code=p.wait()
        except Exception as e: GLib.idle_add(self.log,str(e)+"\n")
        GLib.idle_add(self.finished,code)
    def finished(self,code):
        self.busy=False
        for b in self.buttons:b.set_sensitive(True)
        self.status.set_text(self._("Finished (exit code {code})").format(code=code))
    def open_log(self,*_):
        p=self.project/"local/run/last.log"
        if p.exists(): subprocess.Popen(["xdg-open",str(p)])
        else:self.log(self._("No run log found yet.\n"))

if __name__=="__main__": Manager().run()
