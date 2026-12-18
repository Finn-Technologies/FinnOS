.PHONY: test
test:
	@mkdir -p target
	@set -e; for profile in apple_silicon macbook; do \
	  $(CXX) -std=c++20 -Isrc tests/unit/test_$${profile}_profile.cpp -o target/$$profile; \
	  target/$$profile; \
	done
