#pragma once

#include "document.hpp"

#include <QVariantList>

namespace finn::printing {

struct Printer {
    QString name;
    QString label;
    QString location;
    QString state;
    QString uuid;
    QString address;
    bool isDefault = false;
    bool configured = false;
    bool accepting = false;

    bool operator==(const Printer&) const = default;
};

struct Directory {
    QList<Printer> printers;
    QString error;
};

struct JobList {
    QVariantList jobs;
    QString error;
};

struct Capabilities {
    Printer printer;
    QList<Paper> papers;
    QStringList colors;
    QStringList sides;
    int maxCopies = 1;
    QString error;
};

struct Ticket {
    Printer printer;
    QString title;
    QString media;
    QString color;
    QString sides;
    int copies = 1;
};

struct Receipt {
    int job = 0;
    QString error;
};

Directory discover();
JobList currentJobs();
Capabilities inspect(const Printer& printer);
Receipt submit(const Ticket& ticket, const QString& path);
QString setDefault(const QString& name);
QString cancelJob(int id);
QString forgetPrinter(const QString& name);
QString connectPrinter(const QString& name, const QString& address);

}  // namespace finn::printing
