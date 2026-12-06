#!/usr/bin/env python3
"""Génère des fiches HP de test (mises en page variées) pour les tests d'extraction.
Usage : python3 tools/gen_datasheet_fixtures.py crates/core/tests/fixtures
Les valeurs sont celles de HP réels (paramètres publics) ; les mises en page imitent les fiches du commerce."""
import os, sys, subprocess
from reportlab.lib.pagesizes import A4
from reportlab.pdfgen import canvas
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.ttfonts import TTFont

out = sys.argv[1] if len(sys.argv) > 1 else "fixtures"
os.makedirs(out, exist_ok=True)
FONT = "Helvetica"
for cand in ["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/dejavu/DejaVuSans.ttf"]:
    if os.path.exists(cand):
        pdfmetrics.registerFont(TTFont("DejaVu", cand)); FONT = "DejaVu"; break
W, H = A4

def header(c, title):
    c.setFont(FONT, 16); c.drawString(40, H - 50, title)
    c.setFont(FONT, 8); c.drawString(40, H - 64, "Professional low frequency transducer - technical data sheet")
    c.setFont(FONT, 9)
    y = H - 90
    for line in ["The driver features a high temperature voice coil and a vented magnet structure.",
                 "Le haut-parleur est conçu pour les caissons de grave en sonorisation.",
                 "Re: see impedance curve on page 2 for details."]:
        c.drawString(40, y, line); y -= 12

# 1. Tableau 4 colonnes « paramètre | symbole | valeur | unité » (style constructeur italien)
def table4(path):
    c = canvas.Canvas(path, pagesize=A4); header(c, "LF18X401 - 18\" woofer")
    rows = [("Resonance frequency", "Fs", "30", "Hz"), ("DC resistance", "Re", "5.4", "Ω"), ("Mechanical Q factor", "Qms", "7.4", ""),
            ("Electrical Q factor", "Qes", "0.31", ""), ("Total Q factor", "Qts", "0.30", ""), ("Equivalent air volume", "Vas", "274", "l"),
            ("Moving mass", "Mms", "215", "g"), ("Mechanical compliance", "Cms", "131", "µm/N"), ("Effective piston area", "Sd", "0.122", "m²"),
            ("BL factor", "BL", "26.5", "T m"), ("Voice coil inductance", "Le", "2.5", "mH"), ("Linear excursion", "Xmax", "± 12", "mm"),
            ("Nominal impedance", "", "8", "Ω"), ("Power handling AES", "", "750", "W"), ("Program power", "", "1500", "W"), ("Sensitivity 1W / 1m", "", "95.6", "dB")]
    y = H - 160; c.setFont(FONT, 10); c.drawString(40, y + 18, "THIELE - SMALL PARAMETERS")
    for r in rows:
        for x, t in zip([40, 230, 330, 400], r): c.drawString(x, y, t)
        y -= 15
    c.save()

# 2. Deux colonnes de paramètres côte à côte (style américain), valeurs collées aux unités
def twocol(path):
    c = canvas.Canvas(path, pagesize=A4); header(c, "KAPPA PRO-15LF-2")
    left = ["Fs 35Hz", "Re 6.5Ω", "Qms 7.30", "Qes 0.34", "Qts 0.32", "Vas 171.0 liters", "Sd 856.3cm²"]
    right = ["Mms 102.0g", "BL 21.6 T-M", "Le 1.40mH", "Xmax 4.3mm", "Pe 500W", "SPL 1W/1m 99.3dB", "Nominal Impedance 8Ω"]
    y = H - 160
    for a, b in zip(left, right):
        c.drawString(60, y, a); c.drawString(320, y, b); y -= 14
    c.save()

# 3. Fiche française, virgules décimales, unités entre parenthèses
def french(path):
    c = canvas.Canvas(path, pagesize=A4); header(c, "the box 18-500/8-A — fiche technique")
    rows = [("Fréquence de résonance Fs (Hz)", "40"), ("Résistance DC Re (Ω)", "5,5"), ("Qms", "7,6"), ("Qes", "0,45"), ("Qts", "0,43"),
            ("Volume équivalent Vas (L)", "208,3"), ("Masse mobile Mms (g)", "185"), ("Compliance Cms (mm/N)", "0,09"), ("Surface émissive Sd (cm²)", "1277"),
            ("Facteur de force BL (T·m)", "23,8"), ("Inductance Le (mH)", "1,3"), ("Débattement linéaire Xmax (mm)", "6"),
            ("Puissance nominale (W)", "500"), ("Puissance crête (W)", "2000"), ("Sensibilité (dB 1 W/1 m)", "96,6"), ("Impédance nominale (Ω)", "8")]
    y = H - 160
    for a, b in rows:
        c.drawString(50, y, a); c.drawRightString(420, y, b); y -= 15
    c.save()

# 4. Versions 4 Ω et 8 Ω côte à côte
def dual(path):
    c = canvas.Canvas(path, pagesize=A4); header(c, "18LW1400 - 18\" neodymium woofer")
    rows = [("", "4 Ω", "8 Ω"), ("Fs", "35 Hz", "36 Hz"), ("Re", "2.9 Ω", "5.6 Ω"), ("Qms", "6.5", "6.8"), ("Qes", "0.36", "0.38"), ("Qts", "0.34", "0.36"),
            ("Vas", "195 l", "190 l"), ("Mms", "240 g", "238 g"), ("Sd", "1150 cm²", "1150 cm²"), ("Bl", "17.9 Tm", "24.6 Tm"), ("Le", "1.0 mH", "1.9 mH"), ("Xmax", "10 mm", "10 mm")]
    y = H - 160
    for r in rows:
        for x, t in zip([60, 200, 300], r): c.drawString(x, y, t)
        y -= 15
    c.save()

table4(f"{out}/table4.pdf"); twocol(f"{out}/twocol.pdf"); french(f"{out}/french.pdf"); dual(f"{out}/dual.pdf")
# 5. Scan : la fiche « table4 » convertie en image (pas de texte), légèrement floue
subprocess.run(["pdftoppm", "-r", "150", "-png", "-singlefile", f"{out}/table4.pdf", f"{out}/scan_tmp"], check=True)
subprocess.run(["convert", f"{out}/scan_tmp.png", "-blur", "0x0.4", "-quality", "85", f"{out}/scan.pdf"], check=True)
os.remove(f"{out}/scan_tmp.png")
print("ok", sorted(os.listdir(out)))
