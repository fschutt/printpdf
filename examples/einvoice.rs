//! A hybrid e-invoice: the invoice as HTML for people, the CII XML inside the PDF for software.
//! The two are made separately; `add_einvoice_attachment` joins them.
//!
//! Run: cargo run --release --example einvoice --features invoices -- [en16931|xrechnung] [out.pdf]
//!
//! The XML is one of the fixtures in tests/assets/einvoice. `scripts/validate-einvoice.sh` checks
//! the output with veraPDF, Mustang and the KoSIT validator.

use std::collections::BTreeMap;

use printpdf::*;

const ROBOTO: &[u8] = include_bytes!("assets/fonts/RobotoMedium.ttf");
const EN16931_XML: &[u8] = include_bytes!("../tests/assets/einvoice/en16931-cii.xml");
const XRECHNUNG_XML: &[u8] = include_bytes!("../tests/assets/einvoice/xrechnung-cii.xml");

const HTML: &str = r#"<html><head><style>
  body { font-family: Roboto; color: #222; font-size: 10pt; }
  h1 { margin: 0 0 4px 0; font-size: 18pt; }
  .muted { color: #666; }
  table { width: 100%; border-collapse: collapse; margin-top: 24px; }
  th { text-align: left; border-bottom: 2px solid #333; padding: 6px 4px; }
  td { border-bottom: 1px solid #ccc; padding: 6px 4px; }
  .right { text-align: right; }
</style></head><body>
  <p class="muted">Muster GmbH, Musterstraße 1, 10115 Berlin</p>
  <p>Beispiel AG<br/>Beispielweg 7<br/>80331 München</p>
  <h1>Rechnung RE-2026-0042</h1>
  <p class="muted">Rechnungsdatum 19.12.2026, Leistungsdatum 15.12.2026, Leitweg-ID 04011000-12345-34</p>
  <table>
    <tr><th>Pos.</th><th>Beschreibung</th><th class="right">Menge</th><th class="right">Preis</th><th class="right">Betrag</th></tr>
    <tr><td>1</td><td>Beratung</td><td class="right">10 h</td><td class="right">120,00 EUR</td><td class="right">1.200,00 EUR</td></tr>
  </table>
  <p class="right">Netto 1.200,00 EUR<br/>USt. 19 % 228,00 EUR<br/><b>Gesamt 1.428,00 EUR</b></p>
  <p>Zahlbar innerhalb von 14 Tagen ohne Abzug auf DE02 1203 0000 0000 2020 51.</p>
</body></html>"#;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let kind = args.get(1).map(String::as_str).unwrap_or("en16931");
    let (xml, profile) = match kind {
        "xrechnung" => (XRECHNUNG_XML, EInvoiceProfile::XRechnung),
        "en16931" => (EN16931_XML, EInvoiceProfile::En16931),
        other => {
            eprintln!("unknown profile {other:?}: use en16931 or xrechnung");
            std::process::exit(2);
        }
    };
    let out = args.get(2).cloned().unwrap_or_else(|| format!("einvoice-{kind}.pdf"));

    let mut fonts = BTreeMap::new();
    fonts.insert("Roboto".to_string(), Base64OrRaw::Raw(ROBOTO.to_vec()));
    let mut warnings = Vec::new();
    let mut doc = match PdfDocument::from_html(HTML, &BTreeMap::new(), &fonts, &GeneratePdfOptions::default(), &mut warnings) {
        Ok(doc) => doc,
        Err(e) => {
            eprintln!("HTML layout failed: {e}");
            std::process::exit(1);
        }
    };
    doc.metadata.info.document_title = "Rechnung RE-2026-0042".to_string();
    doc.metadata.info.author = "Muster GmbH".to_string();
    doc.metadata.info.creator = "printpdf einvoice example".to_string();
    doc.metadata.info.producer = "printpdf".to_string();

    // The visible invoice is done; the XML is attached as the profile asks.
    if let Err(e) = doc.add_einvoice_attachment(xml.to_vec(), &EInvoiceOptions::new(profile)) {
        eprintln!("{e}");
        std::process::exit(1);
    }
    let bytes = doc.save(&PdfSaveOptions::default(), &mut warnings);
    for w in &warnings {
        eprintln!("warning: {w:?}");
    }
    if let Err(e) = std::fs::write(&out, &bytes) {
        eprintln!("cannot write {out}: {e}");
        std::process::exit(1);
    }
    println!("{out}: {} bytes, {} ({})", bytes.len(), profile.conformance_level(), profile.file_name());
}
