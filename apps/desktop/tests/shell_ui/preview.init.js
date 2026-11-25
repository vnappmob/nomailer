// A window that was never shown gets no animation frames in WKWebView,
// and PDF.js draws a page in steps scheduled with requestAnimationFrame.
// A timer stands in for it here; scenario reports whether frames came.
window.__qaFrames = 0;
{
  const native = window.requestAnimationFrame.bind(window);
  native(() => window.__qaFrames++);
  window.requestAnimationFrame = (cb) => setTimeout(() => cb(performance.now()), 16);
}
// A message with a text file, a picture, an HTML file and a PDF attached.
(() => {
  const content = "BT /F1 18 Tf 40 100 Td (Synthetic PDF) Tj ET 0 0 0 rg 20 20 60 30 re f";
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
    // Text in a standard font, and a filled black box that needs no font.
    `<< /Length ${content.length} >>\nstream\n${content}\nendstream`,
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
  ];
  let pdf = "%PDF-1.4\n";
  const offsets = [];
  objects.forEach((o, i) => {
    offsets.push(pdf.length);
    pdf += `${i + 1} 0 obj\n${o}\nendobj\n`;
  });
  const xref = pdf.length;
  pdf += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map((n) => `${String(n).padStart(10, "0")} 00000 n \n`).join("")}`;
  pdf += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
  const pixel = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
  window.__nomailerStubOverrides = {
    loadMessage: () => ({
      subject: "Quarterly planning notes",
      from: [{ name: "Avery Example", email: "avery@example.test" }],
      to: [{ name: "Pilot", email: "pilot@example.test" }],
      cc: [],
      date: Math.floor(Date.now() / 1000) - 3600,
      text: "Notes",
      html: "<!doctype html><html><head></head><body><p>Notes</p></body></html>",
      blockedRemote: 0,
      remotePolicy: "block",
      attachments: [
        { index: 0, name: "notes.txt", contentType: "text/plain", size: 40, inline: false, shownInBody: false },
        { index: 1, name: "chart.png", contentType: "image/png", size: 68, inline: false, shownInBody: false },
        { index: 2, name: "report.pdf", contentType: "application/pdf", size: pdf.length, inline: false, shownInBody: false },
        { index: 3, name: "page.html", contentType: "text/html", size: 10, inline: false, shownInBody: false },
      ],
    }),
    attachmentData: (_id, index) =>
      Number(index) === 1
        ? Uint8Array.from(atob(pixel), (c) => c.charCodeAt(0))
        : Number(index) === 2
          ? new TextEncoder().encode(pdf)
          : new TextEncoder().encode("Synthetic notes\nSecond line"),
  };
})();
