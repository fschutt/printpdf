## printpdf vs. other PDF libraries

### printpdf vs. lopdf

- **printpdf**: A higher-level API for reading and writing PDFs, with support for graphics, text rendering and page layout.
- **lopdf**: Low-level PDF manipulation, suited to tasks such as concatenating PDFs or post-processing. Often used together with other libraries (including printpdf) when post-processing is needed.

### printpdf vs. genpdf

- **printpdf**: Offers direct control over PDF elements with a lower-level API that closely maps to PDF structures.
- **genpdf**: Built on top of printpdf. A higher-level document generation API with automatic page layout and text wrapping. Suited to document-focused applications where layout is handled automatically; it gives up some fine-grained control.

### printpdf vs. pdf-writer

- **printpdf**: Both high-level convenience functions and access to lower-level PDF structures.
- **pdf-writer**: A PDF writer built for minimalism and performance, with a strongly typed API. More low-level than printpdf, with less abstraction and potentially better performance for some tasks.

### printpdf vs. Typst-based solutions (krilla, typst-pdf)

- **printpdf**: Direct PDF generation with programmatic control over all elements.
- **Typst-based libraries**: Much faster rendering than LaTeX-based solutions, with a modern document syntax. Suited to text-heavy documents with complex layouts, but they require learning the Typst markup language.

### When to choose printpdf

Use printpdf when you need:

- Both reading and writing in a single library
- Graphics and SVG support
- Font embedding with Unicode support
- Direct control over PDF structures while still having convenience functions
- HTML conversion capabilities (experimental)

Choose one of the alternatives when:

- You need a higher-level document layout system (→ genpdf)
- Your application is performance-sensitive (→ pdf-writer)
- You mainly need to manipulate existing PDFs and are comfortable with a very low-level API (→ lopdf)
- You have complex document typesetting needs (→ Typst-based solutions)
