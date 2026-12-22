using System.Drawing;
using System.Drawing.Drawing2D;
using System.Globalization;
using System.Windows.Forms;

namespace OpenPaintr.PrintHelper;

internal static class Program
{
    [STAThread]
    private static int Main(string[] args)
    {
        try
        {
            string? title = null;
            string? pngPath = null;
            double dpiX = 96.0;
            double dpiY = 96.0;

            for (var i = 0; i < args.Length; i++)
            {
                switch (args[i])
                {
                    case "--title":
                        if (i + 1 >= args.Length || string.IsNullOrEmpty(args[i + 1]))
                        {
                            return Error("missing document title after --title");
                        }
                        title = args[++i];
                        break;
                    case "--dpi-x":
                        if (i + 1 >= args.Length || !TryParsePositiveDpi(args[++i], out dpiX))
                        {
                            dpiX = 96.0;
                        }
                        break;
                    case "--dpi-y":
                        if (i + 1 >= args.Length || !TryParsePositiveDpi(args[++i], out dpiY))
                        {
                            dpiY = 96.0;
                        }
                        break;
                    default:
                        if (args[i].StartsWith("--", StringComparison.Ordinal))
                        {
                            return Error($"unknown argument: {args[i]}");
                        }
                        pngPath ??= args[i];
                        break;
                }
            }

            if (string.IsNullOrEmpty(title))
            {
                return Error("missing required --title <document-title>");
            }
            if (string.IsNullOrEmpty(pngPath))
            {
                return Error("missing required <png-path>");
            }

            using var image = Image.FromFile(pngPath);

            var doc = new PrintDocument
            {
                DocumentName = title,
            };

            doc.PrintPage += (_, e) =>
            {
                if (e.Graphics is null || e.MarginBounds.Width <= 0 || e.MarginBounds.Height <= 0)
                {
                    e.HasMorePages = false;
                    return;
                }

                using var whiteBrush = new SolidBrush(Color.White);
                e.Graphics.FillRectangle(whiteBrush, e.MarginBounds);

                // Physical image size in hundredths of an inch.
                var physicalWidth = image.Width * 100.0 / dpiX;
                var physicalHeight = image.Height * 100.0 / dpiY;
                if (physicalWidth <= 0 || physicalHeight <= 0)
                {
                    e.HasMorePages = false;
                    return;
                }

                // Scale down proportionally to fit the margin bounds,
                // never upscaling, preserving aspect ratio.
                var scale = Math.Min(1.0, Math.Min(
                    e.MarginBounds.Width / physicalWidth,
                    e.MarginBounds.Height / physicalHeight));
                var destWidth = physicalWidth * scale;
                var destHeight = physicalHeight * scale;

                var destRect = new RectangleF(
                    e.MarginBounds.Left + (e.MarginBounds.Width - destWidth) / 2f,
                    e.MarginBounds.Top + (e.MarginBounds.Height - destHeight) / 2f,
                    (float)destWidth,
                    (float)destHeight);

                e.Graphics.InterpolationMode = InterpolationMode.HighQualityBicubic;
                e.Graphics.DrawImage(image, destRect);

                e.HasMorePages = false;
            };

            using var dialog = new PrintDialog
            {
                UseEXDialog = true,
                AllowSomePages = false,
                Document = doc,
            };

            if (dialog.ShowDialog() != DialogResult.OK)
            {
                return 2;
            }

            doc.Print();
            return 0;
        }
        catch (Exception ex)
        {
            return Error(ex.Message);
        }
    }

    private static bool TryParsePositiveDpi(string value, out double dpi)
    {
        if (double.TryParse(value, NumberStyles.Float, CultureInfo.InvariantCulture, out dpi)
            && double.IsFinite(dpi)
            && dpi > 0)
        {
            return true;
        }

        dpi = 96.0;
        return false;
    }

    private static int Error(string message)
    {
        Console.Error.WriteLine($"openpaintr-print-helper: {message}");
        return 1;
    }
}
