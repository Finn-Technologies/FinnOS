#include "system/directory_login.hpp"

#include <cassert>
#include <string>

int main() {
    using namespace finn::sys;
    for (const char* bad : {
             "", "root:3000:4000", "finn:3000:4000", "greeter:3000:4000", "nobody:3000:4000",
             "test:2999:4000", "test:3000:998", "x:60000:60001", "x:65535:3000",
             "x:4294967296:3000", "x:03000:3000", "x:3000:3000,", "x:3000:3000,broken",
             "x:3000:3000,x:3001:3000", "x:3000:3000,y:3000:3000", "x:3000:3000:3001",
             "x\n:3000:3000", "x:3000:3000\n", "../x:3000:3000", "-x:3000:3000"}) {
        assert(directory_roster(bad).empty());
    }
    std::string roster;
    for (int i = 0; i < 128; ++i) {
        if (i) roster += ',';
        roster += "user" + std::to_string(i) + ":" + std::to_string(3000 + i) + ":3000";
    }
    assert(directory_roster(roster).size() == 128);
    assert(directory_roster(roster + ",extra:3200:3000").empty());

    const auto users = directory_roster("lisa:24001:24010,mark:65536:2147483647");
    assert(users.size() == 2);
    Account user;
    user.username = "lisa";
    user.home = "/home/lisa";
    user.shell = "/bin/bash";
    user.uid = 24001;
    user.gid = 24010;
    assert(directory_identity_matches(users[0], user));
    assert(!directory_identity_matches(users[1], user));
    auto changed = user;
    changed.uid++;
    assert(!directory_identity_matches(users[0], changed));
    changed = user;
    changed.gid = 0;
    assert(!directory_identity_matches(users[0], changed));
    changed = user;
    changed.home += "/..";
    assert(!directory_identity_matches(users[0], changed));
    changed = user;
    changed.shell = "/bin/false";
    assert(!directory_identity_matches(users[0], changed));

    const std::string header(kKcmHeadings);
    const std::string row = "lisa@SCHOOL.TEST    KCM:24001:7558\n";
    assert(session_cache(header + row, user) == "KCM:24001:7558");
    assert(session_cache(header + row + row, user).empty());
    assert(session_cache(row, user).empty());
    for (const char* bad : {"", "lisa@SCHOOL.TEST    KCM:24001:\n", "other@REALM KCM:24001:5\n",
                            "lisa@REALM FILE:/tmp/cache\n", "lisa@REALM KCM:24002:4\n",
                            "lisa@REALM KCM:24001:4\nUser=root\n", "lisa@R KCM:24001:%U\n",
                            "lisa@R KCM:24001:2 -A\n", "lisa@R KCM:24001:2"}) {
        assert(session_cache(header + bad, user).empty());
    }
}
