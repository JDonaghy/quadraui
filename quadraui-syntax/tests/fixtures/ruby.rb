# comment
module Shapes
  class Circle
    def initialize(radius)
      @radius = radius
    end

    def area
      return nil unless @radius
      3.14 * @radius ** 2 + 1
    end
  end
end

puts Shapes::Circle.new(2).area if true
x = :sym
s = "a\n"
