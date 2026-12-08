// Stand-in for a program that can only be typed into: no network, no import. Save appends the row
// to a local file that scripts/teach_proof.py reads. Every field filled and button pressed goes to a
// second file, so the proof sees an act whether or not a row came of it.
using System; using System.Drawing; using System.IO; using System.Windows.Forms;
class ReceivingLog : Form {
  readonly TextBox[] boxes = new TextBox[4];
  readonly FlowLayoutPanel rows = new FlowLayoutPanel { Location = new Point(20, 230), Size = new Size(430, 260), FlowDirection = FlowDirection.TopDown, WrapContents = false, AutoScroll = true };
  // Something else may be reading the file: wait for it rather than crash the program.
  static void Add(string file, string line) {
    for (int i = 0; ; i++)
      try { File.AppendAllText(@"C:\bg\" + file, line + "\r\n"); return; }
      catch (IOException) { if (i == 100) throw; System.Threading.Thread.Sleep(20); }
  }
  static void Note(string what) { Add("events.txt", what); }
  void Row(string text) {
    var line = new FlowLayoutPanel { AutoSize = true, WrapContents = false };
    var delete = new Button { Text = "Delete" };
    delete.Click += delegate { Note("delete|" + text); rows.Controls.Remove(line); };
    line.Controls.Add(new Label { Text = text, Width = 300, Height = 24 });
    line.Controls.Add(delete); rows.Controls.Add(line);
  }
  ReceivingLog() {
    Text = "Receiving Log"; ClientSize = new Size(470, 500); StartPosition = FormStartPosition.Manual; Location = new Point(540, 80);
    string[] names = { "PO", "Item", "Qty", "Condition" };
    for (int i = 0; i < names.Length; i++) {
      string name = names[i];
      Controls.Add(new Label { Text = name, Location = new Point(24, 24 + i * 40), AutoSize = true, TabIndex = i * 2 });
      var box = boxes[i] = new TextBox { AccessibleName = name, Location = new Point(120, 20 + i * 40), Width = 270, TabIndex = i * 2 + 1 };
      box.TextChanged += delegate { if (box.Text != "") Note("type|" + name + " " + box.Text); };
      Controls.Add(box);
    }
    var saved = new Label { Location = new Point(300, 187), AutoSize = true };
    var save = new Button { Text = "Save", Location = new Point(120, 182), TabIndex = 9 };
    save.Click += delegate {
      var cells = Array.ConvertAll(boxes, b => b.Text.Trim());
      Note("save|" + string.Join(" ", cells));
      Add("received.txt", string.Join("|", cells));
      Row(string.Join(", ", cells));
      saved.Text = "Saved " + boxes[0].Text;
      foreach (var b in boxes) b.Clear();
    };
    var submit = new Button { Text = "Submit order", Location = new Point(200, 182), Width = 90, TabIndex = 10 };
    submit.Click += delegate { Note("submit|"); saved.Text = "Order submitted"; };
    Controls.Add(save); Controls.Add(submit); Controls.Add(saved); Controls.Add(rows);
    Row("PO-7000, Old test line, 1, OK");
  }
  protected override bool ShowWithoutActivation { get { return true; } }
  [STAThread] static void Main() { Application.Run(new ReceivingLog()); }
}
