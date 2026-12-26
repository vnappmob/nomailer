#!/usr/bin/env python3
"""Writes the synthetic files the tests of the Office file window show (card ux-142).

    python3 ui/e2e/office/make.py

Every name, number and address in them is invented. After a change, record the answers of the
reader again (`record.mjs`).
"""
import os
import zipfile
from xml.sax.saxutils import escape

HERE = os.path.dirname(os.path.abspath(__file__))
XML = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
PKG = "http://schemas.openxmlformats.org/package/2006/relationships"
TYPES = "http://schemas.openxmlformats.org/package/2006/content-types"
SML = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
WML = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
PML = "http://schemas.openxmlformats.org/presentationml/2006/main"
DML = "http://schemas.openxmlformats.org/drawingml/2006/main"


def write(name, main, parts, types):
    """`main` is the part the package starts from; `types` maps parts to content types."""
    over = "".join(f'<Override PartName="/{p}" ContentType="{t}"/>' for p, t in types.items())
    parts = {
        "[Content_Types].xml": f'<Types xmlns="{TYPES}"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        f'<Default Extension="xml" ContentType="application/xml"/>{over}</Types>',
        "_rels/.rels": rels([("officeDocument", main, None)]),
        **parts,
    }
    with zipfile.ZipFile(os.path.join(HERE, name), "w", zipfile.ZIP_DEFLATED) as z:
        for path, text in parts.items():
            # A fixed date: the same file every time.
            z.writestr(zipfile.ZipInfo(path, (2026, 12, 26, 0, 0, 0)), XML + text, zipfile.ZIP_DEFLATED)


def rels(targets):
    out = "".join(
        f'<Relationship Id="rId{n}" Type="{REL}/{kind}" Target="{escape(target)}"{mode or ""}/>'
        for n, (kind, target, mode) in enumerate(targets, 1)
    )
    return f'<Relationships xmlns="{PKG}">{out}</Relationships>'


# ---- the workbook ----

ITEMS = [
    ("Packing material", 45500, 45500, 46200, 45500, 47000, 45500),
    ("Pallet rental", 17900, 17900, 17900, 18400, 18400, 18400),
    ("Delivery trips", 24800, 22300, 26000, 24800, 27300, 24800),
    ("Shelving repair", 6200, 0, 3100, 0, 6200, 0),
    ("Forklift service", 9400, 9400, 9400, 9400, 9400, 9400),
    ("Electricity", 31200, 29800, 30600, 32900, 35100, 36400),
    ("Cleaning", 7800, 7800, 7800, 7800, 7800, 7800),
    ("Safety training", 0, 12500, 0, 0, 12500, 0),
    ("Insurance", 15000, 15000, 15000, 15000, 15000, 15000),
]
# Styles: 1 title, 2 note, 3 head, 4 head to the right, 5 number, 6 bold number, 7 total, 8 total number, 9 link
STYLES = f"""<styleSheet xmlns="{SML}"><numFmts count="1"><numFmt numFmtId="164" formatCode="#,##0;-#,##0;&quot;–&quot;"/></numFmts>
<fonts count="7"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="14"/><name val="Calibri"/></font>
<font><sz val="11"/><color rgb="FF5B6470"/><name val="Calibri"/></font><font><b/><sz val="11"/><color rgb="FFFFFFFF"/><name val="Calibri"/></font>
<font><b/><sz val="11"/><name val="Calibri"/></font><font><u/><sz val="11"/><color rgb="FF0563C1"/><name val="Calibri"/></font><font><sz val="11"/><name val="Calibri"/></font></fonts>
<fills count="4"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill>
<fill><patternFill patternType="solid"><fgColor rgb="FF1F4E5F"/></patternFill></fill><fill><patternFill patternType="solid"><fgColor rgb="FFE6EEF0"/></patternFill></fill></fills>
<borders count="1"><border/></borders><cellStyleXfs count="1"><xf/></cellStyleXfs>
<cellXfs count="10"><xf/><xf fontId="1" applyFont="1"/><xf fontId="2" applyFont="1"/><xf fontId="3" fillId="2" applyFont="1" applyFill="1"/>
<xf fontId="3" fillId="2" applyFont="1" applyFill="1" applyAlignment="1"><alignment horizontal="right"/></xf><xf numFmtId="164" applyNumberFormat="1"/>
<xf numFmtId="164" fontId="4" applyNumberFormat="1" applyFont="1"/><xf fontId="4" fillId="3" applyFont="1" applyFill="1"/>
<xf numFmtId="164" fontId="4" fillId="3" applyNumberFormat="1" applyFont="1" applyFill="1"/><xf fontId="5" applyFont="1"/></cellXfs></styleSheet>"""


def cell(col, row, value, style=0):
    at = f'r="{chr(65 + col)}{row}" s="{style}"'
    if isinstance(value, str):
        return f'<c {at} t="inlineStr"><is><t xml:space="preserve">{escape(value)}</t></is></c>'
    return f"<c {at}><v>{value}</v></c>"


def sheet(rows, widths=(), links=()):
    """`links`: cell, relationship id or None, place in the file or None."""
    cols = "".join(f'<col min="{n}" max="{n}" width="{w}" customWidth="1"/>' for n, w in enumerate(widths, 1))
    data = "".join(f'<row r="{r}">{"".join(cell(c, r, *v) for c, v in enumerate(cells))}</row>' for r, cells in sorted(rows.items()))
    hyper = "".join(f'<hyperlink ref="{at}"' + (f' r:id="{rid}"' if rid else "") + (f' location="{escape(place)}"' if place else "") + "/>" for at, rid, place in links)
    return (
        f'<worksheet xmlns="{SML}" xmlns:r="{REL}">' + (f"<cols>{cols}</cols>" if cols else "") + f"<sheetData>{data}</sheetData>"
        + (f"<hyperlinks>{hyper}</hyperlinks>" if hyper else "") + "</worksheet>"
    )


def workbook():
    rows = {1: [("Warehouse budget 2027", 1)], 2: [("Amounts in thousand VND", 2)]}
    rows[4] = [("Item", 3)] + [(m, 4) for m in ("Jan", "Feb", "Mar", "Apr", "May", "Jun", "First half")]
    for n, (item, *months) in enumerate(ITEMS):
        rows[5 + n] = [(item,)] + [(m, 5) for m in months] + [(sum(months), 6)]
    columns = [sum(i[c] for i in ITEMS) for c in range(1, 7)]
    rows[14] = [("Total", 7)] + [(c, 8) for c in columns] + [(sum(columns), 8)]
    rows[16] = [("Notes", 7)]
    rows[17] = [("Delivery trips assume 20 to 22 trips a month at the 2027 quote.",)]
    rows[19] = [("Quote of the supplier", 9)]
    rows[20] = [("www.harbor.example", 9)]
    rows[21] = [("See the rates", 9)]
    links = [("A19", "rId1", None), ("A20", "rId2", None), ("A21", None, "Rates!B3")]
    sheets = [
        ("Summary", None, sheet(rows, (28.7, *[13.6] * 6, 15.3), links)),
        ("Suppliers", None, sheet({1: [("Supplier", 3), ("Contact", 3)], 2: [("Harbor Supplies",), ("ann@example.test",)], 3: [("North Pallets",), ("ben@example.test",)]}, (24, 28))),
        ("Delivery trips", None, sheet({r: [(f"Trip {r}",), (1240 + r, 5)] for r in range(1, 400)}, (18, 14))),
        ("Internal", "hidden", sheet({1: [("Not shown",)]})),
        ("Rates", None, sheet({1: [("Rate", 3), ("VND", 4)], 2: [("Trip",), (1240000, 5)], 3: [("Pallet",), (17900, 5)]}, (18, 14))),
    ]
    names = "".join(
        f'<sheet name="{n}" sheetId="{k}" r:id="rId{k}"' + (f' state="{s}"' if s else "") + "/>" for k, (n, s, _) in enumerate(sheets, 1)
    )
    parts = {
        "xl/workbook.xml": f'<workbook xmlns="{SML}" xmlns:r="{REL}"><sheets>{names}</sheets></workbook>',
        "xl/_rels/workbook.xml.rels": rels([("worksheet", f"worksheets/sheet{k}.xml", None) for k in range(1, len(sheets) + 1)] + [("styles", "styles.xml", None)]),
        "xl/styles.xml": STYLES,
        "xl/worksheets/_rels/sheet1.xml.rels": rels(
            [("hyperlink", "https://harbor.example/quote-2027", ' TargetMode="External"'), ("hyperlink", "https://elsewhere.example/login", ' TargetMode="External"')]
        ),
    }
    base = "application/vnd.openxmlformats-officedocument.spreadsheetml"
    types = {"xl/workbook.xml": f"{base}.sheet.main+xml", "xl/styles.xml": f"{base}.styles+xml"}
    for k, (_, _, xml) in enumerate(sheets, 1):
        parts[f"xl/worksheets/sheet{k}.xml"] = xml
        types[f"xl/worksheets/sheet{k}.xml"] = f"{base}.worksheet+xml"
    write("warehouse-budget-2027.xlsx", "xl/workbook.xml", parts, types)


# ---- the document ----


def run(text, size=22, bold=False, color=None):
    props = f'<w:rFonts w:ascii="{"Calibri" if bold else "Cambria"}" w:hAnsi="{"Calibri" if bold else "Cambria"}"/>' + ("<w:b/>" if bold else "") + (f'<w:color w:val="{color}"/>' if color else "") + f'<w:sz w:val="{size}"/>'
    return f'<w:r><w:rPr>{props}</w:rPr><w:t xml:space="preserve">{escape(text)}</w:t></w:r>'


def para(content, after=160, more=""):
    return f'<w:p><w:pPr>{more}<w:spacing w:after="{after}" w:line="300" w:lineRule="auto"/></w:pPr>{content}</w:p>'


def head(text, level):
    return para(run(text, 34 if level == 1 else 24, True, "1F4E5F"), 120, f'<w:keepNext/><w:outlineLvl w:val="{level - 1}"/>')


def document():
    def table(rows):
        border = "".join(f'<w:{s} w:val="single" w:sz="4" w:color="9AA5A3"/>' for s in ("top", "left", "bottom", "right", "insideH", "insideV"))
        body = "".join("<w:tr>" + "".join(f'<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr>{para(run(c, 20, n == 0), 40)}</w:tc>' for c in r) + "</w:tr>" for n, r in enumerate(rows))
        return f'<w:tbl><w:tblPr><w:tblW w:w="9000" w:type="dxa"/><w:tblBorders>{border}</w:tblBorders></w:tblPr><w:tblGrid>{"<w:gridCol w:w=\"3000\"/>" * 3}</w:tblGrid>{body}</w:tbl>'

    body = [
        head("Delivery agreement (draft 3)", 1),
        para(run("This draft sets out how Harbor Supplies delivers packing material and pallets to the warehouse during 2027. Changes since draft 2 are in clauses 3 and 4.")),
        head("1. Scope", 2),
        para(run("Harbor Supplies provides delivery on working days between 08:00 and 12:00. Each delivery is confirmed by email one working day ahead.")),
        head("2. Orders", 2),
        para(run("Orders are placed by email before 15:00. An order placed later is handled on the next working day.")),
        head("3. Prices", 2),
        table([("Item", "Unit", "2027 price (VND)"), ("Packing material", "Month", "45,500,000"), ("Pallet rental", "Month", "17,900,000"), ("Delivery", "Trip", "1,240,000")]),
        head("4. Payment", 2),
        para(run("Invoices are issued on the last working day of the month and are due within 15 days. A late delivery reduces the price of that trip by 10 percent.")),
        head("5. Changes", 2),
        para(run("Either side can ask for a change in writing.")),
    ]
    for page, title in enumerate(("Annex A. Opening hours", "Annex B. Contacts", "Annex C. Signatures"), 2):
        body.append('<w:p><w:r><w:br w:type="page"/></w:r></w:p>')
        body.append(head(title, 1))
        body.append(para(run(f"This annex is page {page} of the draft and is filled in when the terms are agreed.")))
    size = '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1100" w:right="1300" w:bottom="1100" w:left="1300"/></w:sectPr>'
    write(
        "contract-draft-v3.docx",
        "word/document.xml",
        {"word/document.xml": f'<w:document xmlns:w="{WML}"><w:body>{"".join(body)}{size}</w:body></w:document>'},
        {"word/document.xml": "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"},
    )


# ---- the presentation ----


def box(n, x, y, w, h, lines, size, bold=False, color="1D2125"):
    text = "".join(
        f'<a:p><a:r><a:rPr lang="en-US" sz="{size}"{" b=\"1\"" if bold else ""}><a:solidFill><a:srgbClr val="{color}"/></a:solidFill><a:latin typeface="Calibri"/></a:rPr><a:t>{escape(t)}</a:t></a:r></a:p>'
        for t in lines
    )
    return (
        f'<p:sp><p:nvSpPr><p:cNvPr id="{n}" name="Text {n}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/></a:xfrm>'
        f'<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr wrap="square"/><a:lstStyle/>{text}</p:txBody></p:sp>'
    )


def bar():
    return (
        '<p:sp><p:nvSpPr><p:cNvPr id="9" name="Bar"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="195072" cy="6858000"/></a:xfrm>'
        '<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="1F4E5F"/></a:solidFill><a:ln><a:noFill/></a:ln></p:spPr></p:sp>'
    )


TREE = '<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>'
NS = f'xmlns:a="{DML}" xmlns:r="{REL}" xmlns:p="{PML}"'
SLIDES = [
    ("Q4 vendor review", ["Warehouse team, 26 November 2026"]),
    ("What changed this quarter", ["New delivery terms from January", "Pallet rental is slightly cheaper", "Two late deliveries in October", "Warehouse move on Saturday"]),
    ("Steps for the move", ["Clear aisle 3 by Friday", "Truck arrives at 07:00", "First delivery on Monday"]),
    ("Who does what", ["Transport: the warehouse team", "Shelving: the supplier"]),
    ("Next steps", ["Confirm the quote", "Sign the agreement"]),
]


def presentation():
    base = "application/vnd.openxmlformats-officedocument.presentationml"
    color = lambda tag, value: f'<a:{tag}><a:srgbClr val="{value}"/></a:{tag}>'
    scheme = "".join(color(t, v) for t, v in zip(("dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink"), ("1D2125", "FFFFFF", "1F4E5F", "E6EEF0", "1F4E5F", "0F766E", "B45309", "6D28D9", "BE123C", "4D7C0F", "0563C1", "954F72")))
    font = '<a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/>'
    fill, line, effect = '<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>' * 3, '<a:ln><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln>' * 3, "<a:effectStyle><a:effectLst/></a:effectStyle>" * 3
    empty = f"<p:cSld><p:spTree>{TREE}</p:spTree></p:cSld>"
    clr = '<p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/>'
    ids = "".join(f'<p:sldId id="{256 + n}" r:id="rId{n + 2}"/>' for n in range(len(SLIDES)))
    parts = {
        "ppt/presentation.xml": f'<p:presentation {NS}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>',
        "ppt/_rels/presentation.xml.rels": rels([("slideMaster", "slideMasters/slideMaster1.xml", None)] + [("slide", f"slides/slide{n + 1}.xml", None) for n in range(len(SLIDES))]),
        "ppt/slideMasters/slideMaster1.xml": f'<p:sldMaster {NS}>{empty}{clr}<p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst></p:sldMaster>',
        "ppt/slideMasters/_rels/slideMaster1.xml.rels": rels([("slideLayout", "../slideLayouts/slideLayout1.xml", None), ("theme", "../theme/theme1.xml", None)]),
        "ppt/slideLayouts/slideLayout1.xml": f'<p:sldLayout {NS}>{empty}<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>',
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels": rels([("slideMaster", "../slideMasters/slideMaster1.xml", None)]),
        "ppt/theme/theme1.xml": f'<a:theme xmlns:a="{DML}" name="Plain"><a:themeElements><a:clrScheme name="Plain">{scheme}</a:clrScheme><a:fontScheme name="Plain"><a:majorFont>{font}</a:majorFont><a:minorFont>{font}</a:minorFont></a:fontScheme>'
        f'<a:fmtScheme name="Plain"><a:fillStyleLst>{fill}</a:fillStyleLst><a:lnStyleLst>{line}</a:lnStyleLst><a:effectStyleLst>{effect}</a:effectStyleLst><a:bgFillStyleLst>{fill}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>',
    }
    types = {
        "ppt/presentation.xml": f"{base}.presentation.main+xml",
        "ppt/slideMasters/slideMaster1.xml": f"{base}.slideMaster+xml",
        "ppt/slideLayouts/slideLayout1.xml": f"{base}.slideLayout+xml",
        "ppt/theme/theme1.xml": "application/vnd.openxmlformats-officedocument.theme+xml",
    }
    for n, (title, lines) in enumerate(SLIDES, 1):
        first = n == 1
        shapes = bar() + box(2, 792000, 2300000 if first else 500000, 10600000, 900000, [title], 5400 if first else 3600, True, "1F4E5F")
        shapes += box(3, 792000, 3300000 if first else 1700000, 10600000, 3200000, lines, 2200, False, "4B5563" if first else "1D2125")
        parts[f"ppt/slides/slide{n}.xml"] = f"<p:sld {NS}><p:cSld><p:spTree>{TREE}{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"
        parts[f"ppt/slides/_rels/slide{n}.xml.rels"] = rels([("slideLayout", "../slideLayouts/slideLayout1.xml", None)])
        types[f"ppt/slides/slide{n}.xml"] = f"{base}.slide+xml"
    write("q4-vendor-review.pptx", "ppt/presentation.xml", parts, types)


workbook()
document()
presentation()
