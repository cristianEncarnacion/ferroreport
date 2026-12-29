using System;
using System.Reflection;

namespace CristianEncarnacion.Ferroreport;

/// <summary>
/// A report engine for .NET: a template and your rows in; a PDF, an Excel workbook, a CSV or a web
/// page out. Templates are JasperReports <c>.jrxml</c> files, rendered without a JVM.
/// </summary>
/// <remarks>
/// <para><see cref="Local()"/> runs the native engine as a child process and feeds it the rows as
/// they are read, so neither the rows nor the document are ever held whole in this process.
/// <see cref="Server"/> talks to a <c>ferroreport serve</c> instance over HTTP instead (a sidecar
/// container, for example). Instances are immutable and safe to share between threads: register one
/// as a singleton.</para>
/// </remarks>
/// <example>
/// <code>
/// var reports = Ferroreport.Local();
///
/// byte[] pdf = await reports.Template("invoice.jrxml")
///     .Rows(lines)                              // a List of dictionaries, or any IEnumerable of them
///     .Param("CUSTOMER", "Distribuidora Caribe")
///     .Locale("es_DO")
///     .RenderAsync();
///
/// // A million rows straight from the database, in constant memory:
/// await using DbDataReader sales = await command.ExecuteReaderAsync();
/// await reports.Template("sales.jrxml").Rows(sales).RenderToAsync("sales.pdf");
/// </code>
/// </example>
public sealed class Ferroreport
{
    private Ferroreport(string? binary, Uri? address, string? token)
    {
        Binary = binary;
        Address = address;
        Token = token;
    }

    /// <summary>The version of this library, and of the engine it downloads when none is installed.</summary>
    public static string Version { get; } = ReadVersion();

    /// <summary>The engine's program; null to look for it.</summary>
    internal string? Binary { get; }

    /// <summary>The server's address; null for the engine on this machine.</summary>
    internal Uri? Address { get; }

    internal string? Token { get; }

    /// <summary>
    /// The engine on this machine: the program named by the environment variable
    /// <c>FERROREPORT_BIN</c>, else <c>ferroreport</c> on the <c>PATH</c>, else a copy downloaded once
    /// from the project's releases (checked against their SHA-256 list) into the user's cache
    /// directory. The environment variable <c>FERROREPORT_DOWNLOAD=0</c>, or the
    /// <see cref="AppContext"/> switch <c>Ferroreport.Download</c> set to false, forbids the download.
    /// </summary>
    /// <returns>An engine. The program is looked for with the first report.</returns>
    public static Ferroreport Local() => new(null, null, null);

    /// <summary>The engine at a path of your own.</summary>
    /// <param name="binary">The <c>ferroreport</c> program.</param>
    /// <returns>An engine that runs that program.</returns>
    public static Ferroreport Local(string binary)
    {
        ArgumentException.ThrowIfNullOrEmpty(binary);
        return new(binary, null, null);
    }

    /// <summary>
    /// A <c>ferroreport serve</c> instance, such as <c>http://reports:8080</c>. Page and row limits
    /// are the server's own.
    /// </summary>
    /// <param name="address">Where the server listens.</param>
    /// <param name="token">Its bearer token; null when it runs without one.</param>
    /// <returns>An engine that sends its reports to that server.</returns>
    public static Ferroreport Server(Uri address, string? token = null)
    {
        ArgumentNullException.ThrowIfNull(address);
        if (!address.IsAbsoluteUri || (address.Scheme != Uri.UriSchemeHttp && address.Scheme != Uri.UriSchemeHttps))
        {
            throw new ArgumentException("the server's address is an http:// or https:// URL", nameof(address));
        }

        return new(null, address, token);
    }

    /// <summary>A report from a template file. Images and subreports are looked up next to it (local engine).</summary>
    /// <param name="path">The <c>.jrxml</c> or <c>.ferro</c> file.</param>
    /// <returns>A report to fill in and render.</returns>
    public Report Template(string path)
    {
        ArgumentException.ThrowIfNullOrEmpty(path);
        return new(this) { TemplatePath = path };
    }

    /// <summary>A report from the text of the template itself (one kept in a database, for example).</summary>
    /// <param name="jrxml">The JRXML.</param>
    /// <returns>A report to fill in and render.</returns>
    public Report Source(string jrxml)
    {
        ArgumentNullException.ThrowIfNull(jrxml);
        return new(this) { TemplateText = jrxml };
    }

    /// <summary>
    /// A report by the name a server knows it by (<c>ferroreport serve --templates</c>):
    /// <c>"sales/invoice"</c> is <c>sales/invoice.jrxml</c> in its templates directory.
    /// </summary>
    /// <param name="name">The template's name.</param>
    /// <returns>A report to fill in and render.</returns>
    /// <exception cref="InvalidOperationException">This engine is not a server.</exception>
    public Report Named(string name)
    {
        ArgumentException.ThrowIfNullOrEmpty(name);
        if (Address is null)
        {
            throw new InvalidOperationException("named templates live on a server: use Ferroreport.Server(...), or Template(path)");
        }

        return new(this) { TemplateName = name };
    }

    private static string ReadVersion()
    {
        // "1.12.1+<commit>": the project file is the only place the version is written in.
        string version = typeof(Ferroreport).Assembly.GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion ?? "";
        int plus = version.IndexOf('+', StringComparison.Ordinal);
        return plus < 0 ? version : version[..plus];
    }
}
