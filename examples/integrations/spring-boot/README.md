# Spring Boot invoice example

Run this directory with Java 17 or newer:

```sh
./mvnw spring-boot:run
```

The Java binding uses `FERROREPORT_BIN` if set, then looks for the engine on the
PATH, and can download its matching release on first use. To use a local build,
set `FERROREPORT_BIN` to the absolute path of the executable before starting the app.

Download the sample invoice in either format:

```sh
curl --fail http://localhost:8080/invoices/1?format=pdf -o invoice.pdf
curl --fail 'http://localhost:8080/invoices/1?format=xlsx' -o invoice.xlsx
```

The controller loads the JRXML from the application classpath and streams each
report to the HTTP response. The in-memory sample contains invoice 1.
