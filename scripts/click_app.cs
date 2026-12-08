// Stand-in for a program that can only be typed into: no network, no import. Save appends the row
// to a local file that scripts/teach_proof.py reads.
using System; using System.Drawing; using System.IO; using System.Windows.Forms;
class ReceivingLog : Form {
  readonly TextBox[] boxes = new TextBox[4];
  ReceivingLog() {
    Text = "Receiving Log"; ClientSize = new Size(420, 250); StartPosition = FormStartPosition.Manual; Location = new Point(560, 240);
    string[] names = { "PO", "Item", "Qty", "Condition" };
    for (int i = 0; i < names.Length; i++) {
      Controls.Add(new Label { Text = names[i], Location = new Point(24, 24 + i * 40), AutoSize = true, TabIndex = i * 2 });
      boxes[i] = new TextBox { AccessibleName = names[i], Location = new Point(120, 20 + i * 40), Width = 270, TabIndex = i * 2 + 1 };
      Controls.Add(boxes[i]);
    }
    var saved = new Label { Location = new Point(120, 218), AutoSize = true };
    var save = new Button { Text = "Save", Location = new Point(120, 182), TabIndex = 9 };
    save.Click += delegate {
      File.AppendAllText(@"C:\bg\received.txt", string.Join("|", Array.ConvertAll(boxes, b => b.Text.Trim())) + "\r\n");
      saved.Text = "Saved " + boxes[0].Text;
      foreach (var b in boxes) b.Clear();
    };
    Controls.Add(save); Controls.Add(saved);
  }
  protected override bool ShowWithoutActivation { get { return true; } }
  [STAThread] static void Main() { Application.Run(new ReceivingLog()); }
}
