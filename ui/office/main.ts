/** The window of a Word, Excel or PowerPoint file (card ux-142, D120). */
import { setFontRequester } from "amba-office-render";
import { createApp } from "vue";
import "../src/app.css";
import "amba-office-vue/dist/amba-office-vue.css";
import "./office.css";
import { watchAppearance } from "../src/lib/prefs";
import { requestFonts } from "./fonts";
import Office from "./Office.vue";

watchAppearance();
setFontRequester(requestFonts);
createApp(Office).mount("#office");
