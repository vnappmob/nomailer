// The second pass is worth something only if its scroll bars take room in
// the layout (card rel-08): a box that overflows is narrower inside than out.
const d = document.createElement("div");
d.style.cssText = "position:fixed;top:0;left:0;width:100px;height:20px;overflow-y:auto";
d.innerHTML = "<div style='height:200px'></div>";
document.body.append(d);
const bar = d.offsetWidth - d.clientWidth;
d.remove();
qa.expect(bar > 0, `the scroll bar takes ${bar} px`);
return { bar };
