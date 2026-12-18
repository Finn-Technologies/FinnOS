#include "printers.hpp"

#include <QCoreApplication>
#include <QPageSize>
#include <QRegularExpression>
#include <QSettings>
#include <QUrl>
#include <cups/cups.h>
#include <algorithm>

namespace finn::printing {
namespace {

QString tr(const char* text) {
    return QCoreApplication::translate("FinnOS", text);
}

// libcups may otherwise prompt on the process's controlling terminal.
void noPrompt() {
    cupsSetPasswordCB2([](const char*, http_t*, const char*, const char*, void*) -> const char* {
        return nullptr;
    }, nullptr);
}

using Http = std::unique_ptr<http_t, decltype(&httpClose)>;
using Info = std::unique_ptr<cups_dinfo_t, decltype(&cupsFreeDestInfo)>;
void freeDest(cups_dest_t* dest) { cupsFreeDests(1, dest); }
using Dest = std::unique_ptr<cups_dest_t, decltype(&freeDest)>;

Http connect(cups_dest_t* dest, unsigned flags = CUPS_DEST_FLAGS_NONE, QByteArray* queue = nullptr) {
    char resource[HTTP_MAX_URI]{};
    Http http(cupsConnectDest(dest, flags, 5000, nullptr,
                              resource, sizeof(resource), nullptr, nullptr), httpClose);
    if (http) httpSetTimeout(http.get(), 15, nullptr, nullptr);
    if (http && queue) {
        // A DNS-SD service can resolve to an already installed queue
        // with a different name. Use the scheduler's actual destination.
        const QByteArray path(resource);
        if (path.startsWith("/printers/") && path.count('/') == 2)
            *queue = QByteArray::fromPercentEncoding(path.mid(sizeof("/printers/") - 1));
    }
    return http;
}

QString option(cups_dest_t* dest, const char* key) {
    return QString::fromUtf8(cupsGetOption(key, dest->num_options, dest->options));
}

Printer describe(cups_dest_t* dest) {
    Printer p;
    p.name = QString::fromUtf8(dest->name);
    p.label = option(dest, "printer-info").trimmed();
    if (p.label.isEmpty()) p.label = p.name;
    p.location = option(dest, "printer-location");
    p.uuid = option(dest, "printer-uuid");
    p.isDefault = dest->is_default;
    p.configured = !option(dest, "printer-uri-supported").isEmpty() &&
                   option(dest, "printer-is-temporary") != "true";
    const int state = option(dest, "printer-state").toInt();
    const auto accepting = option(dest, "printer-is-accepting-jobs");
    p.accepting = accepting == "true" && state != IPP_PSTATE_STOPPED;
    if (accepting == "false") p.state = tr("Not accepting jobs");
    else if (state == IPP_PSTATE_STOPPED) p.state = tr("Paused");
    else if (state == IPP_PSTATE_PROCESSING) p.state = tr("Printing");
    else if (state == IPP_PSTATE_IDLE) p.state = tr("Idle");
    else if (!p.configured) p.state = tr("Discovered");
    return p;
}

int collect(void* data, unsigned flags, cups_dest_t* dest) {
    if (!dest || !dest->name || dest->instance) return 1;
    auto& list = *static_cast<QList<Printer>*>(data);
    auto printer = describe(dest);
    const auto found = std::find_if(list.begin(), list.end(), [&](const Printer& p) {
        return p.name == printer.name;
    });
    if (flags & CUPS_DEST_FLAGS_REMOVED) {
        if (found != list.end()) list.erase(found);
    } else if (found == list.end()) list.append(printer);
    else if (printer.configured || (!found->configured && found->uuid.isEmpty())) *found = printer;
    return 1;
}

QString jobState(ipp_jstate_t state) {
    switch (state) {
    case IPP_JSTATE_PENDING: return tr("Waiting");
    case IPP_JSTATE_HELD: return tr("On hold");
    case IPP_JSTATE_PROCESSING: return tr("Printing");
    case IPP_JSTATE_STOPPED: return tr("Stopped");
    case IPP_JSTATE_CANCELED: return tr("Canceled");
    case IPP_JSTATE_ABORTED: return tr("Aborted");
    case IPP_JSTATE_COMPLETED: return tr("Completed");
    }
    return {};
}

struct Jobs {
    cups_job_t* list = nullptr;
    int count = cupsGetJobs2(CUPS_HTTP_DEFAULT, &list, nullptr, 1, CUPS_WHICHJOBS_ACTIVE);
    ~Jobs() { cupsFreeJobs(count, list); }
};

QStringList choices(http_t* http, cups_dest_t* dest, cups_dinfo_t* info, const char* key,
                    const QStringList& recognized) {
    QStringList values;
    const auto supported = cupsFindDestSupported(http, dest, info, key);
    const auto preferred = cupsFindDestDefault(http, dest, info, key);
    if (!supported) return values;
    const auto initial = preferred ? QString::fromUtf8(ippGetString(preferred, 0, nullptr)) : QString();
    for (int i = 0; i < ippGetCount(supported); ++i) {
        const auto value = QString::fromUtf8(ippGetString(supported, i, nullptr));
        if (!recognized.contains(value) || values.contains(value)) continue;
        if (value == initial) values.prepend(value);
        else values.append(value);
    }
    return values;
}

QList<Paper> media(http_t* http, cups_dest_t* dest, cups_dinfo_t* info) {
    QList<Paper> result;
    cups_size_t standard{};
    const bool hasDefault = cupsGetDestMediaDefault(http, dest, info, 0, &standard);
    const int count = cupsGetDestMediaCount(http, dest, info, 0);
    // IPP media sizes and margins use hundredths of a millimetre.
    constexpr double pt = 72.0 / 2540;
    for (int i = 0; i < count; ++i) {
        cups_size_t item{};
        if (!cupsGetDestMediaByIndex(http, dest, info, i, 0, &item) ||
            item.width <= 0 || item.length <= 0 || !item.media[0]) continue;
        const QSizeF mm(item.width / 100.0, item.length / 100.0);
        const QPageSize size(mm, QPageSize::Millimeter);
        QString label = size.id() == QPageSize::Custom
            ? tr("%1 × %2 mm").arg(mm.width()).arg(mm.height()) : size.name();
        if (QString::fromUtf8(item.media).endsWith("_borderless"))
            label = tr("%1 (borderless)").arg(label);
        Paper page{QString::fromUtf8(item.media), label, QSizeF(item.width * pt, item.length * pt),
                   QMarginsF(item.left * pt, item.top * pt, item.right * pt, item.bottom * pt)};
        if (Layout{page}.printable().isEmpty()) continue;
        result.append(page);
    }
    // CUPS often sorts by width, putting photo stock before everyday paper.
    const auto priority = [&](const Paper& page) {
        if (hasDefault && page.key == QString::fromUtf8(standard.media)) return 0;
        if (page.key.startsWith("iso_a4_") || page.key.startsWith("na_letter_")) return 1;
        if (page.key.startsWith("iso_a3_") || page.key.startsWith("na_tabloid_")) return 2;
        return 3;
    };
    std::stable_sort(result.begin(), result.end(), [&](const Paper& a, const Paper& b) {
        return priority(a) < priority(b);
    });
    return result;
}

struct Options {
    cups_option_t* list = nullptr;
    int count = 0;
    void add(const char* key, const QString& value) {
        if (!value.isEmpty()) count = cupsAddOption(key, value.toUtf8().constData(), count, &list);
    }
    ~Options() { cupsFreeOptions(count, list); }
};

QString validateAddress(const QString& name, const QUrl& url) {
    static const QRegularExpression queueName(R"(^[A-Za-z0-9][A-Za-z0-9_-]{0,62}\z)");
    if (!queueName.match(name).hasMatch()) return tr("Use letters, numbers, hyphens or underscores for the printer name.");
    if (!url.isValid() || (url.scheme() != "ipp" && url.scheme() != "ipps") ||
        url.host().isEmpty() || url.authority().contains('@') || url.hasQuery() || url.hasFragment() ||
        url.port() == 0 || url.path().contains(QChar::Null) || url.toEncoded().size() >= HTTP_MAX_URI)
        return tr("Enter an ipp:// or ipps:// address without credentials.");
    return {};
}

// CUPS can expire a temporary queue between sessions. Only contact the
// address on an explicit connection or selection, never during discovery.
QString ensureQueue(const QString& name, const QUrl& url) {
    noPrompt();
    const auto key = name.toUtf8();
    Dest previous(cupsGetNamedDest(CUPS_HTTP_DEFAULT, key.constData(), nullptr), freeDest);
    if (previous) {
        if (option(previous.get(), "printer-is-temporary") == "true" &&
            QUrl(option(previous.get(), "device-uri")) == url) return {};
        return tr("A printer with this name already exists.");
    }
    Dest dest(cupsGetDestWithURI(key.constData(), url.toEncoded().constData()), freeDest);
    if (dest) {
        // Verify the device before requesting a temporary queue. A scheduler
        // can accept an address while the printer itself is unreachable.
        auto device = connect(dest.get(), CUPS_DEST_FLAGS_DEVICE);
        if (!device) return tr("Could not connect to this printer.");
        Info direct(cupsCopyDestInfo(device.get(), dest.get()), cupsFreeDestInfo);
        if (!direct) return tr("Could not connect to this printer.");
        auto http = connect(dest.get());
        if (http) {
            Info info(cupsCopyDestInfo(http.get(), dest.get()), cupsFreeDestInfo);
            Dest queue(cupsGetNamedDest(CUPS_HTTP_DEFAULT, key.constData(), nullptr), freeDest);
            if (info && queue && QUrl(option(queue.get(), "device-uri")) == url) return {};
        }
    }
    return tr("Could not connect to this printer.");
}

void includeSaved(QList<Printer>& list) {
    QSettings saved("FinnOS", "Printers");
    saved.setFallbacksEnabled(false);
    for (const auto& name : saved.childKeys()) {
        const QUrl url = QUrl::fromEncoded(saved.value(name).toByteArray(), QUrl::StrictMode);
        if (!validateAddress(name, url).isEmpty()) continue;
        auto it = std::find_if(list.begin(), list.end(), [&](const Printer& p) {
            return p.name.compare(name, Qt::CaseInsensitive) == 0;
        });
        if (it == list.end()) {
            Printer printer;
            printer.name = printer.label = name;
            printer.state = tr("Saved");
            it = list.insert(list.end(), printer);
        }
        it->address = url.toString(QUrl::FullyEncoded);
        if (it->location.isEmpty()) it->location = url.host();
    }
}

}  // namespace

Directory discover(bool includeJobs) {
    noPrompt();
    Directory directory;
    Http server(httpConnect2(cupsServer(), ippPort(), nullptr, AF_UNSPEC, cupsEncryption(),
                             1, 3000, nullptr), httpClose);
    if (!server || !cupsEnumDests(0, 1200, nullptr, 0,
            static_cast<cups_ptype_t>(CUPS_PRINTER_FAX | CUPS_PRINTER_SCANNER | CUPS_PRINTER_3D),
            collect, &directory.printers)) {
        directory.error = tr("The print service is unavailable.");
    }
    includeSaved(directory.printers);
    if (includeJobs && directory.error.isEmpty()) {
        auto jobs = currentJobs();
        directory.jobs = std::move(jobs.jobs);
        directory.error = jobs.error;
    }
    return directory;
}

Directory currentJobs() {
    noPrompt();
    Directory directory;
    Jobs jobs;
    if (jobs.count < 0) directory.error = tr("Could not read the print queue.");
    for (int i = 0; i < jobs.count; ++i) {
        const auto& job = jobs.list[i];
        directory.jobs.append(QVariantMap{{"id", job.id}, {"title", QString::fromUtf8(job.title)},
            {"printer", QString::fromUtf8(job.dest)}, {"state", jobState(job.state)}});
    }
    return directory;
}

Capabilities inspect(const Printer& printer) {
    noPrompt();
    Capabilities caps;
    if (!printer.address.isEmpty()) {
        caps.error = ensureQueue(printer.name, QUrl(printer.address));
        if (!caps.error.isEmpty()) return caps;
    }
    caps.error = tr("Could not connect to this printer.");
    Dest dest(cupsGetNamedDest(CUPS_HTTP_DEFAULT, printer.name.toUtf8().constData(), nullptr), freeDest);
    if (!dest) return caps;
    QByteArray name(dest->name);
    const bool advertised = option(dest.get(), "device-uri").startsWith("dnssd:");
    auto http = connect(dest.get(), CUPS_DEST_FLAGS_NONE, advertised ? &name : nullptr);
    if (!http) return caps;
    Dest queue(cupsGetNamedDest(CUPS_HTTP_DEFAULT, name.constData(), nullptr), freeDest);
    if (!queue) return caps;
    Info info(cupsCopyDestInfo(http.get(), queue.get()), cupsFreeDestInfo);
    if (!info) return caps;
    caps.printer = describe(queue.get());
    if (!printer.address.isEmpty() && QUrl(option(queue.get(), "device-uri")) != QUrl(printer.address))
        return caps;
    if (printer.configured && !printer.uuid.isEmpty() && printer.uuid != caps.printer.uuid)
        return caps;
    if (!caps.printer.accepting) {
        caps.error = tr("This print queue is paused or unavailable.");
        return caps;
    }
    caps.papers = media(http.get(), queue.get(), info.get());
    if (caps.papers.isEmpty()) {
        caps.error = tr("This printer did not report any paper sizes.");
        return caps;
    }
    caps.colors = choices(http.get(), queue.get(), info.get(), "print-color-mode",
                          {"color", "monochrome", "auto"});
    caps.sides = choices(http.get(), queue.get(), info.get(), "sides",
                         {"one-sided", "two-sided-long-edge", "two-sided-short-edge"});
    if (auto copies = cupsFindDestSupported(http.get(), queue.get(), info.get(), "copies")) {
        int maximum = 0;
        if (ippGetRange(copies, 0, &maximum) == 1 && maximum > 0)
            caps.maxCopies = std::min(9999, maximum);
    }
    caps.error.clear();
    return caps;
}

Receipt submit(const Ticket& ticket, const QString& path) {
    noPrompt();
    Dest dest(cupsGetNamedDest(CUPS_HTTP_DEFAULT, ticket.printer.name.toUtf8().constData(), nullptr),
              freeDest);
    if (!dest || !describe(dest.get()).accepting ||
        option(dest.get(), "printer-uuid") != ticket.printer.uuid)
        return {0, tr("The printer changed or stopped accepting jobs. Refresh and try again.")};
    auto http = connect(dest.get());
    if (!http) return {0, tr("Could not connect to this printer.")};
    Info info(cupsCopyDestInfo(http.get(), dest.get()), cupsFreeDestInfo);
    if (!info) return {0, tr("Could not connect to this printer.")};
    Options options;
    options.add("document-format", CUPS_FORMAT_PDF);
    options.add("copies", QString::number(ticket.copies));
    // libcups can give borderless variants a synthetic media key. Pass
    // the advertised dimensions and margins when the key is not an IPP name.
    if (cupsCheckDestSupported(http.get(), dest.get(), info.get(), "media",
                               ticket.media.toUtf8().constData())) {
        options.add("media", ticket.media);
    } else {
        const int count = cupsGetDestMediaCount(http.get(), dest.get(), info.get(), 0);
        bool matched = false;
        for (int i = 0; i < count; ++i) {
            cups_size_t size{};
            if (!cupsGetDestMediaByIndex(http.get(), dest.get(), info.get(), i, 0, &size) ||
                QString::fromUtf8(size.media) != ticket.media) continue;
            const int updated = cupsAddDestMediaOptions(http.get(), dest.get(), info.get(), 0,
                                                        &size, options.count, &options.list);
            matched = updated > options.count;
            options.count = updated;
            break;
        }
        if (!matched) return {0, tr("The paper size is unavailable. Refresh and try again.")};
    }
    options.add("sides", ticket.sides);
    options.add("print-color-mode", ticket.color);
    // Pages are already imposed at the selected size with the device's
    // margins. A second round of scaling would shrink the preview.
    options.add("print-scaling", "none");
    const int id = cupsPrintFile2(http.get(), dest->name, QFile::encodeName(path).constData(),
        ticket.title.toUtf8().constData(), options.count, options.list);
    if (id <= 0) return {0, tr("Could not queue the print job. %1").arg(
        QString::fromUtf8(cupsLastErrorString()))};
    return {id, {}};
}

QString setDefault(const QString& name) {
    noPrompt();
    cups_dest_t* list = nullptr;
    const int count = cupsGetDests2(CUPS_HTTP_DEFAULT, &list);
    const auto key = name.toUtf8();
    bool ok = false;
    if (count > 0 && cupsGetDest(key.constData(), nullptr, count, list)) {
        cupsSetDefaultDest(key.constData(), nullptr, count, list);
        ok = cupsSetDests2(CUPS_HTTP_DEFAULT, count, list) == 0;
    }
    cupsFreeDests(count, list);
    return ok ? QString() : tr("Could not set the default printer.");
}

QString cancelJob(int id) {
    noPrompt();
    Jobs jobs;
    for (int i = 0; i < jobs.count; ++i) {
        const auto& job = jobs.list[i];
        if (id > 0 && job.id == id &&
            cupsCancelJob2(CUPS_HTTP_DEFAULT, job.dest, id, 0) < IPP_STATUS_ERROR_BAD_REQUEST)
            return {};
    }
    return tr("Could not cancel this job. It may have already finished.");
}

QString connectPrinter(const QString& name, const QString& address) {
    const QUrl url(address, QUrl::StrictMode);
    if (const auto error = validateAddress(name, url); !error.isEmpty()) return error;
    if (const auto error = ensureQueue(name, url); !error.isEmpty()) return error;
    QSettings saved("FinnOS", "Printers");
    saved.setValue(name, url.toEncoded());
    saved.sync();
    return saved.status() == QSettings::NoError ? QString() : tr("Could not remember this printer.");
}

QString forgetPrinter(const QString& name) {
    QSettings saved("FinnOS", "Printers");
    if (!name.isEmpty() && saved.childKeys().contains(name)) {
        saved.remove(name);
        saved.sync();
        if (saved.status() == QSettings::NoError) return {};
    }
    return tr("Could not forget this printer.");
}

}  // namespace finn::printing
