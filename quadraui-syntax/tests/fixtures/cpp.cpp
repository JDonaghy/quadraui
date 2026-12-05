#include <vector>
// comment
namespace geo {

class Shape {
public:
    virtual double area() const = 0;
};

template <typename T>
T twice(T value) { return value * 2; }

}

int main() {
    std::vector<int> v{1, 2};
    auto s = R"(raw)";
    if (v.size() > 0 && true) { v.push_back(twice(3)); }
    return nullptr == nullptr ? 0 : 1;
}
