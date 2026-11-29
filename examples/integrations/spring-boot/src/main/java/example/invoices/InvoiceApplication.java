package example.invoices;

import io.github.cristianencarnacion.ferroreport.Ferroreport;
import io.github.cristianencarnacion.ferroreport.Format;
import java.io.IOException;
import java.math.BigDecimal;
import java.nio.charset.StandardCharsets;
import java.time.LocalDate;
import java.util.List;
import java.util.Map;
import org.springframework.boot.SpringApplication;
import org.springframework.boot.autoconfigure.SpringBootApplication;
import org.springframework.core.io.ClassPathResource;
import org.springframework.http.HttpStatus;
import org.springframework.http.MediaType;
import org.springframework.http.ResponseEntity;
import org.springframework.web.bind.annotation.GetMapping;
import org.springframework.web.bind.annotation.PathVariable;
import org.springframework.web.bind.annotation.RequestParam;
import org.springframework.web.bind.annotation.RestController;
import org.springframework.web.server.ResponseStatusException;
import org.springframework.web.servlet.mvc.method.annotation.StreamingResponseBody;

@SpringBootApplication
public class InvoiceApplication {
    public static void main(String[] args) {
        SpringApplication.run(InvoiceApplication.class, args);
    }
}

@RestController
class InvoiceController {
    private static final MediaType XLSX = MediaType.parseMediaType(
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");
    private final Ferroreport engine = Ferroreport.local();
    private final String template;
    private final List<Map<String, Object>> items = List.of(
            Map.of("sku", "P-1", "description", "Notebook", "qty", 2,
                    "price", new BigDecimal("4.50"), "discount", BigDecimal.ZERO));

    InvoiceController() throws IOException {
        template = new ClassPathResource("reports/invoice.jrxml").getContentAsString(StandardCharsets.UTF_8);
    }

    @GetMapping("/invoices/{id}")
    ResponseEntity<StreamingResponseBody> invoice(@PathVariable long id,
            @RequestParam(defaultValue = "pdf") String format) {
        if (id != 1) {
            throw new ResponseStatusException(HttpStatus.NOT_FOUND);
        }
        Format output = switch (format) {
            case "pdf" -> Format.PDF;
            case "xlsx" -> Format.XLSX;
            default -> throw new ResponseStatusException(HttpStatus.BAD_REQUEST, "Use pdf or xlsx");
        };
        StreamingResponseBody body = stream -> engine.source(template)
                .rows(items)
                .param("COMPANY", "Example Stationery")
                .param("INVOICE_NO", "INV-1")
                .param("CUSTOMER", "Example Books")
                .param("ISSUED", LocalDate.of(2026, 1, 15))
                .param("TAX_RATE", new BigDecimal("0.10"))
                .format(output)
                .renderTo(stream);
        return ResponseEntity.ok()
                .contentType(output == Format.PDF ? MediaType.APPLICATION_PDF : XLSX)
                .header("Content-Disposition", "attachment; filename=invoice-" + id + "." + format)
                .body(body);
    }
}
