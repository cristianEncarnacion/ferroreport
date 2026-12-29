# ferroreport for .NET

**Reports in milliseconds from C#, F# and VB**: a template and your rows in; a PDF, an Excel
workbook, a Word document, a PowerPoint presentation, an OpenDocument spreadsheet or text, a CSV or
a web page out. Templates are the JasperReports `.jrxml` files you already have, rendered without a
JVM. The library has no package dependencies.

Rows are read from a `DbDataReader` or any `IEnumerable` as the report needs them and pages are
written as they are finished, so neither the rows nor the document are ever held whole in your
process.

```csharp
using CristianEncarnacion.Ferroreport;

var reports = Ferroreport.Local();

byte[] pdf = await reports.Template("reports/invoice.jrxml")
    .Rows(lines)                                  // List<Dictionary<string, object?>>, or any IEnumerable of them
    .Param("CUSTOMER", "Distribuidora Caribe")
    .Locale("es_DO")
    .RenderAsync();

// Straight from the database to a file, in constant memory:
await using DbDataReader sales = await command.ExecuteReaderAsync();
await reports.Template("reports/sales.jrxml")
    .Rows(sales)
    .MaxPages(50_000).Timeout(TimeSpan.FromMinutes(2))
    .RenderToAsync("sales.pdf", cancellationToken);   // .xlsx, .docx, .pptx, .ods, .odt, .csv and .html work the same way
```

## Install

**It is not on NuGet yet.** Until it is, use it from this repository, at the tag of a release that
has it (1.12.1 or later). Either reference the project:

```sh
git clone https://github.com/cristianEncarnacion/ferroreport      # or: git submodule add
dotnet add MyApp.csproj reference ferroreport/bindings/dotnet/src/Ferroreport/Ferroreport.csproj
```

or make the package yourself and keep it in a folder (or a private feed) of yours:

```sh
dotnet pack ferroreport/bindings/dotnet/src/Ferroreport -o packages
dotnet nuget add source "$PWD/packages" --name ferroreport
dotnet add MyApp.csproj package Ferroreport
```

.NET 8 or newer. The namespace is `CristianEncarnacion.Ferroreport`.

## The engine

The library runs the native `ferroreport` engine, which it looks for in this order:

1. the path you give to `Ferroreport.Local(path)`, or the environment variable `FERROREPORT_BIN`;
2. `ferroreport` on the `PATH`;
3. a copy it downloads once from this project's
   [releases](https://github.com/cristianEncarnacion/ferroreport/releases) (the release with the
   library's own version, checked against the release's SHA-256 list) into the user's cache
   directory. There are builds for Linux and macOS (x64 and arm64) and Windows (x64).

In a container, install the engine in the image and turn the download off, so nothing is fetched at
run time:

```dockerfile
COPY --from=ghcr.io/cristianencarnacion/ferroreport /ferroreport /usr/local/bin/ferroreport
ENV FERROREPORT_DOWNLOAD=0
```

The project file can turn it off too:

```xml
<ItemGroup>
  <RuntimeHostConfigurationOption Include="Ferroreport.Download" Value="false" />
</ItemGroup>
```

Or run the engine as a server next to your application and talk to it over HTTP:

```csharp
var reports = Ferroreport.Server(new Uri("http://reports:8080"), Environment.GetEnvironmentVariable("FERROREPORT_TOKEN"));
byte[] pdf = await reports.Named("invoice").Rows(lines).Param("CUSTOMER", "Caribe").RenderAsync();
```

## API

| Call | Does |
|---|---|
| `Ferroreport.Local()`, `Local(path)` | The engine on this machine, as a child process per report |
| `Ferroreport.Server(uri, token)` | A `ferroreport serve` instance. Rows are sent to it one per line as they are read, so a large reader is never in memory here or there, and the answer is the whole document or an exception |
| `.Template(path)`, `.Source(jrxml)`, `.Named(name)` | A report from a file, from JRXML text, or by the name a server knows it by |
| `.Rows(IEnumerable<IReadOnlyDictionary<string, object?>>)`, `.Rows(DbDataReader)` | The rows, read one at a time. Nested dictionaries and lists feed subreports and tables. For a `DataTable`, `.Rows(table.CreateDataReader())` |
| `.Param(name, value)`, `.Params(values)` | Report parameters |
| `.Locale("es_DO")`, `.Now(DateTime)` | Number and date formatting; the value of `new Date()` in expressions |
| `.Format(Format.Pdf \| Xlsx \| Docx \| Pptx \| Ods \| Odt \| Csv \| Html)` | The output format (`RenderToAsync(path)` goes by the extension). `format.MediaType()` is its `Content-Type` |
| `.MaxPages(n)`, `.MaxRows(n)` | Stop a report that grows past what you expect: `MaxRows` counts the rows of subreports and datasets too (local engine; a server has its own limits). To Excel, ODS and ODT the engine reads every row before it starts, so rows without an end are stopped by `Timeout` |
| `.Timeout(TimeSpan)` | Stops a render that takes longer, the wait for your rows included |
| `.CsvSafe()`, `.XlsxNumbers()` | Guard CSV against spreadsheet formulas in the data; numbers as numbers in Excel and ODS |
| `.Tagged()`, `.PdfA("3b")`, `.Attach(path)` | A tagged PDF, for screen readers; PDF/A, for archiving; a file inside the PDF (local engine) |
| `.Password(user, owner)`, `.Permissions("print", ...)` | An encrypted PDF. The passwords reach the local engine through its environment, not its command line |
| `.Resources(folder)` | An extra folder for images and subreports (local engine) |
| `.RenderAsync(cancellationToken)` | The document's bytes |
| `.RenderToAsync(path, cancellationToken)` | Writes the file page by page; if it fails nothing is left behind, and a file that was there stays |
| `.RenderToAsync(stream, cancellationToken)` | Writes to a stream as the document is made (an HTTP response) |

- **Values** are converted for you, whatever the culture of the thread: `decimal` keeps every digit
  (`185.00m` arrives as `185.00`), `DateTime`, `DateOnly` and `DateTimeOffset` become dates and
  print the date and time they show, with no change of time zone, `byte[]` becomes an image, and
  `DBNull` is null. A value of a class of your own becomes its `ToString()`: give its fields as a
  dictionary instead.
- **Errors** are a `FerroreportException` with the engine's message. If your rows throw, the
  exception says so and has yours inside, and no document comes out of half of the rows.
- **Cancelling** kills the engine's process (or closes the request), deletes the temporary files
  and throws `OperationCanceledException`.
- **Rows are read on the thread pool** while the report renders. When the task ends, nobody is
  reading them; until then, leave the reader and its connection alone.
- `Ferroreport` is immutable and thread-safe: keep one. A `Report` is built and rendered once.

## ASP.NET Core

```csharp
builder.Services.AddSingleton(Ferroreport.Local());

app.MapGet("/invoices/{id:long}.pdf", async (long id, HttpContext http, Ferroreport reports, InvoiceStore invoices) =>
{
    Invoice invoice = await invoices.FindAsync(id);
    http.Response.ContentType = Format.Pdf.MediaType();
    await reports.Template("reports/invoice.jrxml")
        .Rows(invoice.Lines.Select(l => new Dictionary<string, object?> { ["sku"] = l.Sku, ["qty"] = l.Qty, ["price"] = l.Price }))
        .Param("CUSTOMER", invoice.Customer)
        .RenderToAsync(http.Response.Body, http.RequestAborted);
});
```

There is a [runnable invoice service](https://github.com/cristianEncarnacion/ferroreport/tree/main/examples/integrations/aspnet-core)
in the examples.

## Tests

```sh
cargo build -p ferroreport-cli
FERROREPORT_BIN="$PWD/target/debug/ferroreport" dotnet test bindings/dotnet/tests/Ferroreport.Tests
```

Without `FERROREPORT_BIN` the tests that render are skipped.
