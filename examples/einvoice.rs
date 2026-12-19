//! Builds a hybrid e-invoice (or Order-X order) from an HTML page and a separate CII XML file.
//!
//! Run: cargo run --release --example einvoice -- [en16931|xrechnung|order-x] [out.pdf]
//!
//! The XML comes from tests/assets/einvoice. Validate the output with scripts/validate-einvoice.sh.

use std::collections::BTreeMap;

use printpdf::*;

const ROBOTO: &[u8] = include_bytes!("assets/fonts/RobotoMedium.ttf");
const EN16931_XML: &[u8] = include_bytes!("../tests/assets/einvoice/en16931-cii.xml");
const XRECHNUNG_XML: &[u8] = include_bytes!("../tests/assets/einvoice/xrechnung-cii.xml");
const ORDER_X_XML: &[u8] = include_bytes!("../tests/assets/einvoice/order-x-basic.xml");

const STYLE: &str = r#"<style>
  body { font-family: Roboto; color: #222; font-size: 10pt; }
  h1 { margin: 0 0 4px 0; font-size: 18pt; }
  .muted { color: #666; }
  table { width: 100%; border-collapse: collapse; margin-top: 24px; }
  th { text-align: left; border-bottom: 2px solid #333; padding: 6px 4px; }
  td { border-bottom: 1px solid #ccc; padding: 6px 4px; }
  .right { text-align: right; }
</style>"#;

const INVOICE_BODY: &str = r#"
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
"#;

const ORDER_BODY: &str = r#"
  <p class="muted">Beispiel AG, Beispielweg 5, 80331 München</p>
  <p>Papierhandel Muster GmbH<br/>Musterstraße 1<br/>10115 Berlin</p>
  <h1>Bestellung PO-2026-0042</h1>
  <p class="muted">Bestelldatum 18.12.2026</p>
  <table>
    <tr><th>Pos.</th><th>Artikel</th><th class="right">Menge</th><th class="right">Preis</th><th class="right">Betrag</th></tr>
    <tr><td>1</td><td>A-100 Druckerpapier A4, 500 Blatt</td><td class="right">20</td><td class="right">5,00 EUR</td><td class="right">100,00 EUR</td></tr>
  </table>
  <p class="right">Netto 100,00 EUR<br/>USt. 19 % 19,00 EUR<br/><b>Gesamt 119,00 EUR</b></p>
"#;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let kind = args.get(1).map(String::as_str).unwrap_or("en16931");
    // XML, format, visible page, title and author.
    let invoice = |xml, profile| {
        (xml, EInvoiceFormat::factur_x(profile), INVOICE_BODY, "Rechnung RE-2026-0042", "Muster GmbH")
    };
    let (xml, format, body, title, author) = match kind {
        "en16931" => invoice(EN16931_XML, FacturXProfile::En16931),
        "xrechnung" => invoice(XRECHNUNG_XML, FacturXProfile::XRechnung),
        "order-x" => (
            ORDER_X_XML,
            EInvoiceFormat::Custom(CustomEInvoice::order_x(OrderXProfile::Basic, OrderXDocumentType::Order)),
            ORDER_BODY,
            "Bestellung PO-2026-0042",
            "Beispiel AG",
        ),
        other => {
            eprintln!("unknown format {other:?}: use en16931, xrechnung or order-x");
            std::process::exit(2);
        }
    };
    let html = format!("<html><head>{STYLE}</head><body>{body}</body></html>");
    let out = args.get(2).cloned().unwrap_or_else(|| format!("einvoice-{kind}.pdf"));

    let mut fonts = BTreeMap::new();
    fonts.insert("Roboto".to_string(), Base64OrRaw::Raw(ROBOTO.to_vec()));
    let mut warnings = Vec::new();
    let mut doc = match PdfDocument::from_html(&html, &BTreeMap::new(), &fonts, &GeneratePdfOptions::default(), &mut warnings) {
        Ok(doc) => doc,
        Err(e) => {
            eprintln!("HTML layout failed: {e}");
            std::process::exit(1);
        }
    };
    doc.metadata.info.document_title = title.to_string();
    doc.metadata.info.author = author.to_string();
    doc.metadata.info.creator = "printpdf einvoice example".to_string();
    doc.metadata.info.producer = "printpdf".to_string();

    // Attach the XML to the finished visible page.
    if let Err(e) = doc.add_einvoice_attachment(xml.to_vec(), &format) {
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
    let attached = &doc.attachments[0].name;
    println!("{out}: {} bytes, {kind} ({attached})", bytes.len());
}
